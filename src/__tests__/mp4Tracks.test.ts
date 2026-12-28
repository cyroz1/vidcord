import { expect, it } from "vitest";
import { mp4Tracks, stepFrame } from "../web/mp4Tracks";

function words(...values: number[]) {
  const bytes = new Uint8Array(values.length * 4);
  const view = new DataView(bytes.buffer);
  values.forEach((v, i) => view.setUint32(i * 4, v));
  return [...bytes];
}
function box(name: string, ...data: number[]) {
  return [...words(data.length + 8), ...new TextEncoder().encode(name), ...data];
}
function movie(count: number, runs: number[], offsets: number[] = [], edits: number[] = []) {
  const table = box(
    "stbl",
    ...box("stsz", ...words(0, 1, count)),
    ...box("stts", ...words(0, runs.length / 2, ...runs)),
    ...offsets
  );
  const media = box(
    "mdia",
    ...box("mdhd", ...words(0, 0, 0, 600)),
    ...box("hdlr", ...words(0, 0, 0x76696465)),
    ...box("minf", ...table)
  );
  return new File(
    [
      new Uint8Array(
        box(
          "moov",
          ...box("mvhd", ...words(0, 0, 0, 600, 1200)),
          ...box("trak", ...edits, ...media)
        )
      ),
    ],
    "test.mp4"
  );
}
it("uses video sample durations even in a two second movie", async () => {
  expect((await mp4Tracks(movie(60, [60, 10])))?.frameRate).toBe(60);
  expect((await mp4Tracks(movie(60, [61, 10])))?.frameRate).toBeUndefined();
});
it("steps in presentation order across irregular frames", async () => {
  const index = await mp4Tracks(
    movie(3, [3, 20], box("ctts", ...words(1 << 24, 3, 1, 0, 1, 30, 1, -30)))
  );
  expect(stepFrame(0, 1, 30, index?.frameTimes)).toBeCloseTo(10 / 600);
  expect(stepFrame(50 / 600, -1, 30, index?.frameTimes)).toBeCloseTo(10 / 600);
  expect(stepFrame(50 / 600, 1, 30, index?.frameTimes)).toBeCloseTo(50 / 600);
});

it("indexes fragmented video and audio from default sample sizes without reading mdat", async () => {
  function track(id: number, kind: number) {
    return box(
      "trak",
      ...box("tkhd", ...words(0, 0, 0, id)),
      ...box(
        "mdia",
        ...box("mdhd", ...words(0, 0, 0, 600)),
        ...box("hdlr", ...words(0, 0, kind)),
        ...box("minf", ...box("stbl", ...box("stsz", ...words(0, 0, 0))))
      )
    );
  }
  function fragment(id: number, count: number) {
    return box(
      "traf",
      ...box("tfhd", ...words(24, id, 10, 2)),
      ...box("tfdt", ...words(0, 600)),
      ...box("trun", ...words(0, count))
    );
  }
  const movie = box("moov", ...track(1, 0x76696465), ...track(2, 0x736f756e), ...box("mvex"));
  const chunks = box("moof", ...fragment(1, 3), ...fragment(2, 5));
  const index = await mp4Tracks(
    new File(
      [new Uint8Array([...movie, ...chunks, ...box("mdat", ...words(0, 0, 0, 0))])],
      "fragmented.mp4"
    )
  );
  expect(index?.frameTimes?.[0]).toBe(1);
  expect(index).toMatchObject({ frames: 3, frameRate: 60, sizes: [10] });
});

it.each([0, 1])("maps version %i empty and media edits onto the movie timeline", async (v) => {
  const entries = v
    ? [0, 600, -1, -1, 65536, 0, 120, 0, 20, 65536]
    : [600, -1, 65536, 120, 20, 65536];
  const edits = box("edts", ...box("elst", ...words(v << 24, 2, ...entries)));
  const index = await mp4Tracks(movie(4, [2, 20, 2, 40], [], edits));
  expect(index?.frameTimes?.[0]).toBe(1);
  expect(stepFrame(1, 1, 30, index?.frameTimes)).toBeCloseTo(1 + 20 / 600);
  expect(stepFrame(1.1, -1, 30, index?.frameTimes)).toBeCloseTo(1 + 20 / 600);
});

it("falls back to rate stepping for unsupported edits", async () => {
  const edits = box("edts", ...box("elst", ...words(0, 1, 120, 0, 0)));
  const index = await mp4Tracks(movie(4, [2, 20, 2, 40], [], edits));
  expect(index?.frameRate).toBe(20);
  expect(index?.frameTimes).toBeUndefined();
});
