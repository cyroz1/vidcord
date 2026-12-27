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
function movie(count: number, runs: number[], offsets: number[] = []) {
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
        box("moov", ...box("mvhd", ...words(0, 0, 0, 600, 1200)), ...box("trak", ...media))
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
    return box("traf", ...box("tfhd", ...words(24, id, 10, 2)), ...box("trun", ...words(0, count)));
  }
  const movie = box("moov", ...track(1, 0x76696465), ...track(2, 0x736f756e), ...box("mvex"));
  const chunks = box("moof", ...fragment(1, 3), ...fragment(2, 5));
  const index = await mp4Tracks(
    new File(
      [new Uint8Array([...movie, ...chunks, ...box("mdat", ...words(0, 0, 0, 0))])],
      "fragmented.mp4"
    )
  );
  expect(index).toMatchObject({ frames: 3, frameRate: 60, sizes: [10] });
});
