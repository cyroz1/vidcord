# vidcord desktop performance and frame accuracy

Each comparison uses the builds and hardware named in its section. The
Windows OBS and Apple M4 comparisons track improvements during 8.0 development.
The historical WebView comparison uses a separate synthetic fixture. None of
these figures is a general speedup over 7.9.

## 8.1 Windows x64 startup and cold seeks

Compared with [40672df](https://github.com/cyroz1/vidcord/commit/40672df)
on a Radeon RX 7900 GRE with 16 logical processors and FFmpeg 9.1.
Both builds used the release e2e harness. Launch numbers are medians from
eight alternating runs per build with warm filesystem caches. They exclude
the first execution of a newly linked executable. The direct-file flow
measures from process launch through presentation. An opening image can
be provisional until the hardware frame arrives.

| H.264 input | Window before → after | First preview before → after |
| --- | ---: | ---: |
| 1080p60, 8 seconds | 56.9 → 51.4 ms | 118.9 → 74.8 ms |
| 720p30, tagged | 56.8 → 50.2 ms | 116.8 → 103.1 ms |
| 2160p30, tagged | 57.5 → 49.4 ms | 151.4 → 145.8 ms |

The cold seek harness starts with an empty preview cache and makes 20
jumps after import, waiting for each exact result. Cache entries can be
reused during the sequence. Each cell shows the 95th percentile in ms
from one paired run, measured at the editor. Feedback includes interim
images. Nearby means within 750 ms of the target. Exact uses the final frame.

| H.264 input | Feedback before → after | Nearby before → after | Exact before → after |
| --- | ---: | ---: | ---: |
| 1080p60, 8 s, GOP 120 | 4.4 → 3.9 | 47 → 29 | 183 → 125 |
| 1080p60, 24 s, GOP 120 | 19.1 → 5.6 | 59 → 48 | 218 → 123 |
| 1080p60, 12 s, GOP 250 | 16.2 → 5.1 | 85 → 99 | 189 → 158 |
| 2160p60, 24 s, GOP 120 | 13.8 → 13.9 | 111 → 111 | 287 → 287 |

The longer GOP showed a slower p95 for nearby images, though the worst
nearby wait fell from 176 to 110 ms. UHD already used the smaller decoder
pool. Decoding forward from a keyframe still dominates its slowest jumps.

To repeat, build with the e2e feature and set `VIDCORD_BENCH_DIR` to a fresh
temporary folder for each run. For launches, pass the file path and set
`VIDCORD_BENCH_FLOW=1`, `VIDCORD_BENCH_ENCODER=libx264` and
`VIDCORD_BENCH_TRIM=0,0.5`. For seeks, use `VIDCORD_BENCH_COLD=1` instead
and place the input in the folder as `clip-0.mp4`. Read `events.csv`.

## 8.1 Windows x64 import and export

Compared with [a0f48d2](https://github.com/cyroz1/vidcord/commit/a0f48d2)
on 16 logical processors with FFmpeg 9.1. Both release builds used the e2e
flow, a 20 MB target, libx264 and an eight-second 1080p60 H.264 testsrc2
clip with a 120-frame GOP and AAC audio. Each row shows medians over six
process launches per build in alternating pairs. File caches stayed warm.
The folder contained the same clip and 3,000 empty text files. FFprobe
confirmed 480 video packets, 480p H.264 and AAC in each output under 20 MB.

| From process start | Baseline | 8.1 working tree |
| --- | ---: | ---: |
| Window, direct file | 48.5 ms | 51 ms |
| First preview, direct file | 113.5 ms | 114 ms |
| First preview, folder | 200 ms | 147 ms |
| Saved export, direct file | 716 ms | 696 ms |
| Saved export, folder | 758.5 ms | 708.5 ms |

The clearest gain was skipping separate metadata requests for unrelated
regular files. Launch and single-file preview differences were small and
varied across runs. Two 20-jump cold scrub runs per build showed no clear
change in exact-frame latency. The Windows decoder can reuse the same GPU
readback for a preroll image and its cache entry. Hardware tests checked
seek pixels against a continuous decode on a 24-second fixture.

## VP9 and AV1 long-GOP seeks on Apple M4

Compared with [e491a8c](https://github.com/cyroz1/vidcord/commit/e491a8c)
using FFmpeg 9.1. Each synthetic 1080p60 fixture has only one keyframe.
The 6-second clips contain 360 frames and the 15-second clips contain 900.
Both release binaries ran four times per fixture in alternating order.
Each run requested five distinct positions at 71.7%, 31%, 85%, 12% and 58%
of the duration. No background preview cache was started. The timer ends
when the application receives the frame. OS file caches stayed intact.

| Clip | Median before | Median after | First jump before | First jump after |
| --- | ---: | ---: | ---: | ---: |
| VP9, 6 s | 168.93 ms | 65.06 ms | 225.22 ms | 224.14 ms |
| VP9, 15 s | 395.82 ms | 177.42 ms | 509.89 ms | 510.43 ms |
| AV1, 6 s | 313.04 ms | 120.63 ms | 404.65 ms | 163.02 ms |
| AV1, 15 s | 762.74 ms | 269.70 ms | 958.16 ms | 345.78 ms |

The first jump starts with no prepared decoder. AV1 benefits on that
first jump from greater frame parallelism. VP9 benefits only when a later
jump can continue from a retained decoder in the same GOP. On the 15-second
VP9 clip, the third and fifth requests took 86 and 177 ms, down from 576
and 396 ms. The other three changed by less than 1 ms each. More frequent
keyframes or pauses longer than the two-second timeout used in this run
can reduce the benefit. The current timeout is ten seconds to accommodate
slower intervening seeks.

In a separate run on the 15-second fixtures, the peak summed RSS of the
test process and children sampled every 10 ms rose from 74 to 196 MiB for
VP9 and from 109 to 267 MiB for AV1. Shared pages may be counted more than
once. The extra memory holds decoder state and in-flight frames. The
existing 24-frame history and 96 MiB JPEG cache limits are unchanged.

Use the FFmpeg commands and encoder options in the next section for the
six-second clips. For the longer test, create a separate directory and
change the duration to 15 seconds and GOP size to 900. Run these commands
from the repository root with that directory named `longer`.

```sh
for clip in longer/vp9.webm longer/av1.mp4; do
  VIDCORD_BENCH_COLD=1 VIDCORD_AV1_SAMPLE="$PWD/$clip" cargo test --manifest-path native/Cargo.toml --release --locked --features e2e benchmark_av1_scrubbing -- --ignored --nocapture
done
VIDCORD_LONG_GOP_DIR="$PWD/longer" cargo test --manifest-path native/Cargo.toml --release --locked --features e2e long_gop_jumps_match_independent_frames -- --ignored
```

## Uncached random jumps across four codecs on Apple M4

This comparison starts from the updated 8.0 working tree in the H.264
trimming experiment below. The new build prepares one idle FFmpeg process
and lets FFmpeg choose the thread count for large HEVC seeks. Both builds
used FFmpeg 9.1. Each six-second 1080p60 fixture contained a single keyframe.
No frame cache was built before the measurements.

| Codec | Baseline median | New median | First request before | First request after |
| --- | ---: | ---: | ---: | ---: |
| H.264 | 82.67 ms | 64.36 ms | 94.04 ms | 95.01 ms |
| HEVC | 109.42 ms | 75.36 ms | 126.87 ms | 107.35 ms |
| VP9 | 189.96 ms | 168.78 ms | 223.97 ms | 223.91 ms |
| AV1 | 335.39 ms | 312.99 ms | 404.40 ms | 405.01 ms |

Each median covers four runs of five requests per build in alternating
order. The targets were 71.7%, 31%, 85%, 12% and 58% of the duration.
The timer ends when the preview receives the frame, before screen presentation.
The first-request columns cover only the first jump of each run, with no
standby process. Later jumps still decode from the original video, but can
overlap executable startup with the preceding seek. OS file caches were
left intact. These measurements apply to the portable FFmpeg path.

To reproduce, use the H.264 fixture command below with output `h264.mp4`.
Keep the input, duration and GOP size and substitute these encoder options
for the other three files.

| File | Encoder options |
| --- | --- |
| hevc.mp4 | `-c:v libx265 -preset ultrafast` |
| vp9.webm | `-c:v libvpx-vp9 -deadline realtime -cpu-used 7 -row-mt 1 -threads 8 -b:v 12M` |
| av1.mp4 | `-c:v libsvtav1 -preset 11 -crf 34` |

Run from the repository root with all four files in the current directory.
The second test compares eight standby seeks per codec pixel for pixel
against individual FFmpeg seeks, including positions near frame boundaries.

```sh
for clip in h264.mp4 hevc.mp4 vp9.webm av1.mp4; do
  VIDCORD_BENCH_COLD=1 VIDCORD_AV1_SAMPLE="$PWD/$clip" cargo test --manifest-path native/Cargo.toml --release --locked --features e2e benchmark_av1_scrubbing -- --ignored --nocapture
done
VIDCORD_SEEK_DIR="$PWD" cargo test --manifest-path native/Cargo.toml --release --locked --features e2e uncached_pixels_match_direct_seeks -- --ignored
```

## Cold H.264 seeks and backward trimming on Apple M4

Both release builds used the 8.0 working tree based on 49459a9, including
the playback timing and drag coalescing fixes. The baseline used six
decoder threads and discarded preroll. The updated build lets FFmpeg
choose the thread count for large H.264 seeks and checks the last 20
preroll frames for reuse. Both used FFmpeg 9.1 and the same six-second
1080p60 clip with one long GOP.

| Measurement | Baseline | Updated |
| --- | ---: | ---: |
| Median uncached random seek | 92.48 ms | 82.94 ms |
| First out-point release | 120.46 ms | 106.22 ms |
| First one-frame backward adjustment | 118.67 ms | 6.30 ms |
| Sum of 20 exact trim latencies | 799.10 ms | 222.95 ms |

The random seek measurement used the five uncached targets of
`benchmark_av1_scrubbing` with this H.264 input, alternating builds over
four runs each. Trimming used the median of three native app runs per
build with a fresh import each time. The first release sets the out point
at 72%, followed by 19 one-frame adjustments. The background cache stays
enabled during this test. Only the first release requires a cold decode
in the updated build on this fixture. A keyframe boundary can shorten
the available history.

```sh
ffmpeg -f lavfi -i testsrc2=size=1920x1080:rate=60 -t 6 -c:v libx264 -preset ultrafast -g 360 cold.mp4
VIDCORD_AV1_SAMPLE="$PWD/cold.mp4" cargo test --manifest-path native/Cargo.toml --locked --release --features e2e benchmark_av1_scrubbing -- --ignored --nocapture
cargo build --manifest-path native/Cargo.toml --locked --release --features e2e
VIDCORD_BENCH_COLD=1 VIDCORD_BENCH_FINE_TRIM=1 python3 native/bench.py native/target/release/vidcord-native cold.mp4
cargo test --manifest-path native/Cargo.toml --locked --release --features e2e backward_trim_pixels_match_independent_accurate_seeks -- --ignored
```

The pixel test compares 84 preview images with independent accurate
FFmpeg seeks, including B-frames, 60 and 30000/1001 fps, off-grid
targets and a keyframe crossing.

## Final Windows AV1 checks

At [4a4847c](https://github.com/cyroz1/vidcord/commit/4a4847c15730b0e8dd4911a5f68efb3f763ee0a8),
the Windows hardware preview was compared with actual full-resolution PNG
snapshots on four 2560×1440, 60 fps OBS recordings. The files ranged from
26 seconds to 59 minutes 43 seconds and used video time bases of 1/60 and
1/15360. At 0, 6.72, 17.28 and 0.5 seconds, the largest mean absolute RGB
channel difference after nearest-neighbor resizing to 540×304 was **1.10**
on a 0–255 scale. The acceptance threshold was 5. A separate full-range
AV1 grayscale fixture measured **2.86** against the saved PNG.

On a 1/60 time base, 6.72 seconds falls between frames 403 and 404.
The preview, snapshot and re-encode now use frame 404. The 6.72–9.72 s
selection produced 180 video frames and 3.000 seconds of audio on two
recordings. Resuming playback on the long capture took **11.5 ms median**
to the next frame across ten short pauses (7–15 ms).

## Windows fine trimming on OBS AV1 captures

Set both `VIDCORD_BENCH_COLD=1` and `VIDCORD_BENCH_FINE_TRIM=1` when
running `native/bench.py` with the release e2e executable. The test sets
the out point at 72% of the video and then moves it back by one frame
19 times, waiting for exact pixels after each release. The comparison
used the same harness on 811063c and the updated decoder on the Ryzen
7 7800X3D and Radeon RX 7900 GRE. All three inputs were 1440p60.

| Recording | First backward nudge before | After | Median of 20 after |
| --- | ---: | ---: | ---: |
| 26 s replay | 207.93 ms | 2.88 ms | 1.35 ms |
| 28 s replay | 357.23 ms | 2.85 ms | 1.46 ms |
| 59 min 43 s capture | 38.69 ms | 2.76 ms | 1.34 ms |

These are individual runs. The initial jumps still took 218, 371 and
43 ms respectively. Unrelated cold jumps on the long recording remained
around 260 ms median. The rolling history reuses up to 32 preroll frames
and performs no background scan of long recordings.

## Windows 8.0 OBS replay checks

Compared c791a3e with the Windows D3D11VA decode path on a Ryzen 7 7800X3D
and Radeon RX 7900 GRE, FFmpeg 9.1. Ran `native/bench.py --flow` with
release e2e builds and 2560×1440 60 fps AV1 recordings with three AAC
tracks. The immediate export used libx264, 854×480, source FPS, 20 MB
and first-track audio. These are single fresh-process measurements with
normal OS caching. They do not measure AMF encoding.

| Launch through saved video | Baseline | With bitrate guard |
| --- | ---: | ---: |
| 26.03 s replay, 36.23 Mbps | 16.473 s | 4.616 s |
| 28.32 s replay, 8.97 Mbps | 5.266 s | 4.405 s |

Both retained the expected video packet counts (1,562 and 1,699) and audio.
The first four seconds of each replay produced identical raw YUV hashes
on CPU and GPU decode, both before and after software scaling. On the
first replay, full-export SSIM against the scaled source was 0.960768
with CPU decode and 0.960783 with D3D11VA in the decoder comparison.
Encoded files can differ.

A 10 s trim starting at 1,965 s in a 0.79 Mbps recording took 0.843 s
with software decode and 2.093 s with D3D11VA. The 8 Mbps lower bound
keeps this case on software decode (0.818–0.981 s in two runs). The
threshold is a heuristic. Hardware and source complexity affect the crossover.

On the first replay the 20-position cold drag test measured 2.38 ms median
to initial feedback and 128 ms median to exact pixels (378 ms p95).
The corresponding baseline was 2.47 ms and 128 ms (378 ms p95).
These random jumps do not exercise coalescing within one frame. The
hardware seek test separately checked pixels against continuous decode.

## Apple M4 — AV1 replay, launch through saved video

Compared 56a52ca with the same optional trim and normalization harness against
direct first presentation, native GPU identification and VideoToolbox AV1
decode. Both used release e2e builds, FFmpeg 9.1, the same 2560×1440 60 fps
AV1 MP4 (28.45 seconds, 32.95 Mbps, three AAC tracks), H.264 VideoToolbox,
20 MB, 480p, source FPS, no crop and normalized first-track audio.

| Median, fresh process | Runs per build | Before | After |
| --- | ---: | ---: | ---: |
| Empty window presentation | 8 | 253.5 ms | 225 ms |
| First replay frame presented | 6 | 287.5 ms | 199 ms |
| Launch to saved trim, 15.5–19.6 s | 3 | 5.230 s | 2.526 s |
| Launch to full saved video | 3 | 42.297 s | 14.058 s |

All twelve exports matched decoded video and PCM SHA-256 hashes within
each selection. The trim retained 246 frames and the full video retained
1,707, both 854×480 at 60 fps. Runs used fresh directories with normal OS
file caching. Background load varied, particularly during the first baseline
full export (89.406 s), which overlapped decoder experiments. The remaining
baseline full runs were 34.671 and 42.297 s. Accelerated runs were 13.637,
14.058 and 14.677 s. These figures describe this Mac only.

## Windows follow-up — forwarded opens, exact seeks and AMF exports

This pass compares the 8.0 working tree from the previous section of work
(documented below) with the bounded device warmup, smaller decoder pool and
four-thread H.264 decode path. Both builds ran on a Ryzen 7 7800X3D and
Radeon RX 7900 GRE with FFmpeg 9.1. Each input was a 24-second 30 fps
H.264/AAC MP4. Numbers are medians except where marked p95 (nearest rank).

| Measurement | Samples per build | Before | After |
| --- | ---: | ---: | ---: |
| Running editor Open With, 1080p | 25 | 101.68 ms | 66.38 ms |
| Running editor Open With, 1080p p95 | 25 | 104.05 ms | 70.44 ms |
| Running editor Open With, 4K | 25 | 127.07 ms | 89.64 ms |
| Running editor Open With, 4K p95 | 25 | 131.85 ms | 93.39 ms |
| Exact scrub, 1080p | 60 | 39.42 ms | 34.17 ms |
| Exact scrub, 1080p p95 | 60 | 80.16 ms | 65.90 ms |
| Exact scrub, 4K | 60 | 77.16 ms | 77.23 ms |
| Exact scrub, 4K p95 | 60 | 160.36 ms | 159.94 ms |
| 1080p to 1080p | 3 | 2.274 s | 1.527 s |
| 4K to 4K | 3 | 6.022 s | 4.348 s |
| 1080p to 480p | 3 | 1.620 s | 1.620 s |
| 4K to 480p | 3 | 2.727 s | 2.741 s |

Open With trials alternated launch order, forwarding a path from a second
process 1.25 seconds after starting an empty editor. Timing ends at the first
successful presentation with a preview texture. A ready device can serve one
import for up to 15 seconds after tool discovery. Waiting raised median
working set from 35.4 to 54.6 MiB. One 1080p check after 18 seconds measured
35.0 vs 40.0 MiB and 107.9 vs 96.4 ms. That check verifies fallback only.
Do not extrapolate the warm p95 to long-idle windows or cold launches.

Exact scrubbing measured UI receipt of the requested frame across three fresh
sessions of 20 jumps. The smaller pool helped 1080p. The existing UHD limit
still applies and 4K timing was essentially flat. Hardware tests compared
21 preview frames per resolution against continuous decoding pixel for pixel.

Source-resolution exports finished 32.8% sooner at 1080p and 27.8% sooner at
4K. On Windows the single-file path can decode 8-bit 4:2:0 H.264 on four CPU
threads while AMF encodes H.264. It requires at least 12 logical CPUs up to
1080p or 16 up to UHD. Scaling and batch jobs keep their original paths.
The paired tests preceded the final low-memory guard. With less than 2 GiB
available physical RAM or a failed memory query both optimizations are skipped.

| Unscaled export resource cost | Before | After |
| --- | ---: | ---: |
| 1080p FFmpeg CPU seconds | 0.61 | 3.19 |
| 4K FFmpeg CPU seconds | 0.97 | 11.47 |
| 1080p peak process-tree working set | 168 MiB | 242 MiB |
| 4K peak process-tree working set | 195 MiB | 581 MiB |

The release e2e harness measured export through save, excluding import, and
sampled the process tree every 25 ms. CPU time uses the last observed FFmpeg
sample. All 24 exports contained audio and 720 video frames. Each of the four
profiles had one SHA-256 digest across all six outputs. These results apply
to this hardware, driver and footage. Small timing differences such as the
0.5% increase for 4K to 480p need more trials to establish a trend.

## Windows startup, Open With, exact seeking and export

This comparison starts from the 8.0 working tree **after** the cache and batch
changes documented below. The same Ryzen 7 7800X3D and Radeon RX 7900 GRE ran
both builds with FFmpeg 9.1. Each input was a 24-second, 30 fps H.264/AAC MP4.
All times are medians unless labeled otherwise.

| Measurement | Samples per build | Before | After |
| --- | ---: | ---: | ---: |
| First launch of newly built executable | 1 | 210.96 ms | 209.01 ms |
| Empty window, fresh process including first launch | 7 | 47.56 ms | 47.22 ms |
| Open With, fresh process, 1080p | 7 | 133.11 ms | 128.95 ms |
| Open With, fresh process, 4K | 7 | 171.76 ms | 145.37 ms |
| Open With, running editor, 1080p | 20 | 100.34 ms | 99.74 ms |
| Open With, running editor, 4K | 7 | 132.05 ms | 131.44 ms |
| Exact scrub, 1080p | 60 | 39.24 ms | 39.24 ms |
| Exact scrub, 1080p, p95 | 60 | 79.63 ms | 79.49 ms |
| Exact scrub, 4K | 60 | 79.96 ms | 77.30 ms |
| Exact scrub, 4K, p95 | 60 | 161.92 ms | 160.24 ms |
| 1080p to 480p | 3 | 1.610 s | 1.612 s |
| 1080p to 1080p | 3 | 2.262 s | 2.265 s |
| 4K to 480p | 3 | 2.716 s | 2.720 s |
| 4K to 4K | 3 | 6.000 s | 5.998 s |

The clearest change was a 15.4% shorter wait for 4K Open With from a fresh
process. Empty startup and export speed were effectively flat. The running
editor's 1080p median varied between rounds. After 13 additional paired trials
the pooled median was nearly unchanged, but p95 rose from 107.70 to 114.35 ms.
Small sample sizes and changing GPU load limit conclusions about slow outliers.

Launch trials alternated release builds with a temporary timestamp immediately
after successful buffer presentation. Timing started before process creation.
File opens passed the path on the command line and waited for presentation with
a preview texture. The running-editor test timed a second process forwarding
the path to an idle window. These measurements exclude Explorer menu time and
monitor scanout. Windows file caches remained enabled throughout. The first
launch is a single observation per executable, with no reboot or cache purge.

The release e2e harness ran three fresh sessions of 20 immediate drags per
input and build, alternating build order. Only the first seek began with a
fresh session cache. Exact latency ends when the UI receives the requested
frame. The p95 uses nearest rank across all 60 timings. Separate hardware
tests compared the initial preview and 20 seeks per clip pixel for pixel at
540 × 304 against continuous decoding. All matched.

Export time starts after metadata is ready and ends at save completion.
Each pair of builds used the same FFmpeg AMF graph, bitrate settings and
audio handling. All 24 files passed the stream and 720-frame checks.
The six MP4s for each input/output pair matched byte for byte by SHA-256.
This verifies equivalence to the previous encode for these clips.

## Native 8.0 before and after the cache and batch changes

Compared the 8.0 working tree against `043e287` on Windows with a Ryzen 7 7800X3D,
Radeon RX 7900 GRE and FFmpeg 9.1. The source was a 24-second, 1920 × 1080,
30 fps H.264/AAC clip. The table shows medians unless specified otherwise.
The strongest gains were lower playback memory and quicker initial drag feedback.
Exact frame latency and export throughput were effectively unchanged.
Builds ran in separate sessions, so small timing differences may reflect system load.

| Measurement | Samples per build | Before | After |
| --- | ---: | ---: | ---: |
| First launch of a new executable to window presentation | 1 | 191.08 ms | 195.29 ms |
| Fresh process to window presentation, including first launch | 10 | 43.45 ms | 43.43 ms |
| Fresh process opened with a file to first preview presentation | 10 | 118.88 ms | 121.03 ms |
| Import to metadata ready | 9 | 39.01 ms | 38.50 ms |
| Import to first preview texture | 6 | 98.98 ms | 92.98 ms |
| Play to first texture | 3 | 3.76 ms | 3.77 ms |
| Immediate drag to feedback | 60 | 5.03 ms | 4.44 ms |
| Immediate drag to exact frame | 60 | 38.26 ms | 38.30 ms |
| Immediate drag to exact frame, p95 | 60 | 75.68 ms | 75.99 ms |
| Repeated seeks | 60 | 1.40 ms | 1.32 ms |
| Varied seeks after playback | 60 | 0.86 ms | 0.84 ms |
| Short forward seeks | 60 | 0.85 ms | 0.84 ms |
| Drag feedback after playback | 60 | 0.82 ms | 0.83 ms |
| Playback CPU, whole machine | 7 | 0.514% | 0.488% |
| Playback working set | 7 | 127.5 MiB | 118.5 MiB |
| Peak playback working set | 7 | 138.2 MiB | 121.9 MiB |
| Export through save, excluding import | 9 | 1.598 s | 1.600 s |

Each startup trial launched a fresh process. Both production
builds had the same temporary timestamp marker immediately after the first successful
surface presentation. File launches waited for the first presentation with a preview
texture. Windows file caching stayed enabled. These timings exclude monitor scanout.

For each build, three full `bench.py` runs and three `VIDCORD_BENCH_COLD=1` runs used
release binaries with the e2e feature. Each immediate-drag run starts on the first
preview and visits 20 positions. Later jumps can reuse earlier decoded frames.
Seek timing ends at the UI texture update. The p95 uses the nearest rank.
Metadata timing uses the interval from load to export readiness on separate file
copies. Preview timing uses the initial import of each session.

Four additional playback runs per build used the same harness and closed after
the eight-second playback interval. CPU includes child processes and is normalized
across 16 logical processors. Memory is the combined working set sampled every 25 ms
and excludes dedicated GPU memory. The peak row reports the median of per-run maxima.
The highest sampled playback peaks were 138.9 MiB before and 140.7 MiB after.
Playback CPU ranged from 0.428% to 0.597% before and 0.466% to 0.661% after.
The median fell slightly, with considerable overlap between runs. The median
CPU during post-import indexing rose from 2.35% to 2.48%. During the scrub
sequence it rose from 0.19% to 0.23%.
The benchmark decodes audio with the device clock and silences the output.

All 18 exports used AMF decode, scaling and H.264 encoding at 854 × 480.
FFprobe found audio and 720 video frames in each file. Every MP4 had the same SHA-256
digest, `50c5e621bedd101ff011bdae265c82be741398c62dbfc5a947c72dd441314d4c`.
The GPU queue depth stayed at four. Varying it from two to sixteen in separate FFmpeg
trials produced no meaningful speedup.

Separate filesystem tests over six runs reduced the median scan for 2,000 empty
MP4 entries from 84 to 29.5 ms and naming 200 same-stem outputs from 137 to 1.43 ms.
These isolate directory traversal and name selection. They exclude probing and encoding.

## Historical Windows comparison with the Tauri 8.0 prototype

**The persistent decoder reduced native playback CPU by 48% and cut median
latency for varied seeks from 75.8 to 53.0 ms.** The native median was 1.38 ms for cached targets
and 3.00 ms for short forward steps. Tauri still handled distant jumps
faster. Changing the frontend did not speed up the measured export.

## Repeated Windows measurements with the smaller AMF queue

This follow-up compares the previous local performance pass against the
current build. Both use the same release e2e instrumentation. Benchmark
playback decodes the audio and uses the device clock but sends silence to
the device. Normal desktop playback and exported audio are unaffected.

Each build had three full runs and three immediate-drag runs per input.
The 24-second H.264/AAC fixtures used 1920 × 1080 and 3840 × 2160 frames
at 30 fps. FFmpeg 9.1 used AMF hardware decoding, vpp_amf scaling and
H.264 AMF encoding on a Radeon RX 7900 GRE with a Ryzen 7 7800X3D.
All 36 exports contained audio and 720 frames at 854 × 480. The SHA-256
hash of the complete MP4 matched across builds for each input.

Each cell shows the previous and current median. Preview combines all six
imports per input. CPU is normalized across 16 logical processors. Peak
working set includes child processes and uses 25 ms sampling. Export
timing starts after import and includes the save. Small differences can
be within normal run-to-run variation.

| Measurement | 1080p before → after | 4K before → after |
| --- | ---: | ---: |
| Metadata ready (ms) | 40.37 → 41.78 | 57.67 → 50.7 |
| Import to preview (ms) | 103.2 → 103.74 | 137.51 → 132.69 |
| Play to first texture (ms) | 3.89 → 4.04 | 17.47 → 19.0 |
| Playback CPU (%) | 0.539 → 0.637 | 0.56 → 0.551 |
| Scrubbing CPU (%) | 0.261 → 0.241 | 0.458 → 0.405 |
| Post-import indexing CPU (%) | 2.144 → 2.592 | 1.899 → 1.152 |
| First load and export CPU (%) | 3.445 → 3.557 | 2.883 → 2.542 |
| Peak during pause and scrubbing (MiB) | 125.4 → 109.0 | 144.9 → 145.5 |
| Peak total working set (MiB) | 178.01 → 171.93 | 182.34 → 173.07 |
| Alternating seeks (ms) | 1.88 → 1.7 | 1.94 → 1.36 |
| Varied seeks (ms) | 1.15 → 1.13 | 1.82 → 1.71 |
| Varied seeks p95 (ms) | 1.48 → 1.46 | 82.28 → 98.8 |
| Forward seeks (ms) | 1.12 → 1.11 | 1.2 → 1.0 |
| Drag feedback after playback (ms) | 1.17 → 1.27 | 1.38 → 0.93 |
| Immediate drag to exact frame (ms) | 39.59 → 38.92 | 81.42 → 80.38 |
| Export request to saved MP4 (ms) | 1608.02 → 1613.45 | 2780.92 → 2700.29 |

The AMF H.264 device path queues four surfaces for encoding. It retains
the previous bitrate, scale algorithm, encoder preset and audio settings.
A trial delaying every index resume by 100 ms slowed 4K jumps. The final
build allows the initial 100 ms settle period and resumes after 12 ms on
subsequent seeks. Only the first jump in each immediate-drag run starts
with an empty history. Results are specific to this machine and driver.

To reproduce the full series, run the native harness below three times per
input with each binary. Repeat with `VIDCORD_BENCH_COLD=1` to measure the
first 20 jumps without playback. Compare the `sha256` lines from both
binaries for the same input. Hashing happens after timing.

## Native 8.0 performance pass against cfb4d56

The following Windows x64 medians compare a clean build of cfb4d56 with
the first optimized working tree on a Ryzen 7 7800X3D and Radeon RX 7900 GRE.
Both ran the release e2e harness with FFmpeg 9.1, D3D11 preview and
AMF decode, scaling and H.264 encode. The 24-second 1080p30 input had
720 frames and AAC audio. Each of four full runs per build played
eight seconds, sought to 80 positions and saved three 854 × 480 MP4s.
FFprobe found 720 frames and audio in all 24 files. Each file was
19,080,915 bytes. The player delivered 240 textures in every run.

| Measurement | Clean | Optimized |
| --- | ---: | ---: |
| Warm launch to first UI callback, 10 alternating launches per build | 32.5 ms | 31.0 ms |
| Import to export-ready metadata | 46.52 ms | 41.20 ms |
| Import to preview texture | 105.82 ms | 101.01 ms |
| Play to first texture | 9.14 ms | 5.63 ms |
| Playback CPU | 0.691% | 0.600% |
| Scrubbing CPU | 0.332% | 0.251% |
| Alternating seeks after playback | 1.78 ms | 1.70 ms |
| Varied seeks after playback | 1.28 ms | 1.08 ms |
| Forward steps | 1.22 ms | 1.07 ms |
| Drag feedback after playback | 1.18 ms | 1.04 ms |
| Peak app working set | 112.35 MiB | 109.67 MiB |
| Peak working set with children | 179.42 MiB | 177.71 MiB |
| Export request to saved file | 1.637 s | 1.613 s |
| Import to saved file | 1.684 s | 1.655 s |

In three additional runs per build, each with 20 jumps immediately
after import, median drag feedback fell from 5.49 to 4.96 ms. Median
exact-frame delivery went from 39.49 to 38.82 ms, with p95 moving from
80.06 to 70.29 ms. Median initial preview in those runs went from
94.08 to 98.12 ms. Only the first jump starts with empty scrub history.

The comparison pools observations within a workload. CPU is the share of
16 logical processors. Working set is sampled about every 25 ms and
reported as the median of per-run peaks. It can double-count shared
pages and miss short peaks. First UI callback and texture delivery
precede display scanout. The first frame can be the initial texture.
The e2e build skips production instance forwarding and update checks.

Results varied across launches. CPU during the short post-import indexing
window rose from 2.38% to 2.98%, and CPU during the first load through
export rose from 3.33% to 3.97%. Peak working set in the interval from
pause through scrubbing rose from 112.35 to 136.40 MiB. The overall peaks
were lower. Export times overlapped across builds, so the small difference
does not establish a repeatable encoding speedup.

## Windows hardware seek regression check

For short clips (up to 30 seconds), the Media Foundation worker uses a bounded
FFprobe packet scan to estimate when continuing a previous decoder position
costs less than seeking from the last keyframe. The packet times only guide
reuse. The requested image still comes from decoded presentation timestamps
or a pair of timestamps observed during continuous decoding. A miss in a
previously untouched region still requires decoding from a random access point.

Only one decoder runs at a time. Up to five additional positions can be held
during scrubbing, with fewer for larger frames. Playback, input replacement
or an idle worker releases the extra positions. A single D3D11 staging
texture is reused across positions. On drivers that require the older CPU
mapping fallback, the worker skips creating additional positions.

Set VIDCORD_GPU_FIXTURE to the local clip and run the following on Windows
to compare the initial frame and the 20 cold seek targets against a
continuous forward decode, pixel for pixel.

```powershell
cargo test --manifest-path native/Cargo.toml --release --locked --features e2e cold_seeks_match_continuous_decode -- --ignored
```

## Earlier random scrubbing measurements after import

Measured on Windows x64 with a Ryzen 7 7800X3D and Radeon RX 7900 GRE.
The local OBS replay was 26.03 seconds of 2560 × 1440 AV1 at 60 fps with
1,562 frames, three AAC streams and keyframes every 250 frames. Each of three
fresh processes made 20 deterministic jumps without playing first, waiting
for the exact image between jumps. Each number is the median across runs
of that run's median, except the first jump and p95 rows. The baseline was
f7de754 with the same drag harness. Its first feedback was already within
750 ms of the target. Timings end at UI receipt, before display scanout.

| Time in ms | Before | After | After 3.2 s idle |
| --- | ---: | ---: | ---: |
| Import to preview | 126.8 | 120.5 | 122.4 |
| First jump, first image | 135.0 | 7.5 | 6.4 |
| First jump, within 750 ms | 135.0 | 132.9 | 6.5 |
| First jump, exact | 211.5 | 214.3 | 278.0 |
| First image across jumps | 156.9 | 5.9 | 6.8 |
| Within 750 ms across jumps | 156.9 | 6.8 | 6.9 |
| Within 750 ms, p95 | 343.0 | 259.5 | 7.9 |
| Exact across jumps | 233.7 | 231.0 | 237.8 |
| Exact, p95 | 416.0 | 413.5 | 396.9 |

Only the first jump begins with an empty scrub cache. Subsequent targets
are distinct but can reuse thumbnails from previous jumps. The first
image can be up to 4.25 seconds early. The speedup is in feedback while
dragging. Exact frame latency remains dominated by decoding from a keyframe
and the first exact jump after idle was slower here. The optional idle
run allows a bounded thumbnail scan on the same hardware decoder.

From the native directory with psutil installed, run each command three
times with the same local recording.

```powershell
cargo build --locked --release --features e2e
$env:VIDCORD_BENCH_COLD = "1"
python bench.py target/release/vidcord-native.exe path/to/replay.mp4
$env:VIDCORD_BENCH_IDLE = "1"
python bench.py target/release/vidcord-native.exe path/to/replay.mp4
Remove-Item Env:VIDCORD_BENCH_COLD, Env:VIDCORD_BENCH_IDLE
```

## Earlier 8.0 playback benchmark on a 1440p60 AV1 recording

Windows x64, Ryzen 7 7800X3D (16 logical CPUs), Media Foundation D3D11
playback, 9.28 s MP4 with three audio streams and keyframes 4.17 s apart.
Compared release builds with the e2e feature against 213f37c. Each column
reports the median of three runs. Each run played eight seconds and
measured 20 requests per seek pattern. CPU includes the app and sampled
children as a percentage of total machine capacity.

| Measurement | Before | After |
| --- | ---: | ---: |
| Playback CPU | 3.043% | 1.140% |
| Frames presented to the UI | 479 | 479 |
| Median playback working set | 219.5 MiB | 215.7 MiB |
| Repeated seeks | 5.74 ms | 1.74 ms |
| Short forward seeks | 2.90 ms | 2.50 ms |
| Varied exact seeks | 221.97 ms | 62.44 ms |
| First drag feedback | 140.97 ms | 5.58 ms |

Times end when the UI receives an image, before display scanout. Dragging
after playback can show a thumbnail within 140 ms of the target. The
decoder resolves the precise frame on release or after 55 ms at rest.
Unvisited regions still require decoding. Varied exact seek medians ranged
from 45 to 225 ms after the change, with individual waits approaching
400 ms. The drag figure should not be used to estimate exact seek time.

To repeat the workload with a local MP4 at least nine seconds long, install
psutil and run from the native directory in PowerShell. The comparison
sampled processes every 35 ms and stopped after the last drag. The standard
runner samples every 80 ms and closes the editor after the final settle delay.

```powershell
cargo build --locked --release --features e2e
$env:VIDCORD_BENCH_PREVIEW_ONLY = "1"
python bench.py target/release/vidcord-native.exe path/to/input.mp4
Remove-Item Env:VIDCORD_BENCH_PREVIEW_ONLY
```

## GPU export and drag feedback

On the Windows system below, these are median seconds from starting a fresh
file import in the running app to a saved MP4. Three trials per cell used
the same H.264 AMF encoder and source files on both paths. FFprobe verified
720 video frames, output height and audio in each file. The warm application
excludes startup, user interaction, file picker time and clipboard actions.

| Source → output | CPU decode and resize | AMF surfaces | Time saved |
| --- | ---: | ---: | ---: |
| 1080p → 480p | 1.068 | 1.035 | 3% |
| 4K → 480p | 4.881 | 2.395 | 51% |
| 1080p → 1080p | 1.567 | 1.468 | 6% |
| 4K → 4K | 4.440 | 4.164 | 6% |

The 20 MB preset scales to 854×480. The CPU path needed three attempts
per 4K file to fit, while the GPU path needed one. This is an end-to-end
gain including retries. Original-size runs used the 500 MB preset without
scaling. Sampled FFmpeg commands showed AMF hardware input and output
surfaces and vpp_amf only on scaled exports. No driver-level copy trace was
taken. The scaling algorithms differ and these timings do not measure quality.

A separate run measured Windows D3D11 interactions. Each seek metric is
the median of 20 requests. Drag feedback uses another set of varied positions
and counts the first interim or final image. Only exact seeks count toward
the other timings. Timings end at the UI texture update, before display scanout.

| Measurement | 1080p | 4K |
| --- | ---: | ---: |
| First preview | 145 ms | 154 ms |
| Cached seek | 1.05 ms | 1.09 ms |
| Forward seek | 2.67 ms | 5.84 ms |
| Varied exact seek | 49.6 ms | 100.7 ms |
| Varied drag feedback | 15.2 ms | 40.7 ms |
| Playback CPU, whole machine capacity | 0.74% | 0.78% |
| Playback working set, process tree | 174 MiB | 285 MiB |

For the 4K fixture change the generation command below to 3840x2160,
8 threads and CRF 22. Run bench.py once per file with VIDCORD_BENCH_EXPORT_ONLY=1
to reproduce the export table. Add VIDCORD_BENCH_ORIGINAL=1 for the original
size and VIDCORD_SOFTWARE_EXPORT=1 for the CPU control. Unset both variables
to return to default scaling and GPU processing.

## Earlier measurements before GPU export

Windows 11 Pro, Ryzen 7 7800X3D, 16 logical processors, Radeon RX 7900 GRE,
125% scaling, FFmpeg 9.0.2. All three runs used instrumented release builds
on the same PC. The Tauri client was an earlier 8.0 prototype. The two Rust
runs used the same executable with D3D11 enabled or disabled. Both used egui
software rendering. The source was a synthetic 24-second 1080p30 H.264 clip
with a two-second GOP and AAC. Other codecs, frame rates, hardware and OSes
can behave differently.

| Measurement | Tauri 8.0 | Native software decode | Native D3D11 |
| --- | ---: | ---: | ---: |
| Startup readiness, median of five | 346 ms | Same executable | 37 ms |
| Idle working set | 391.4 MiB | 33.1 MiB | 33.0 MiB |
| Idle CPU, sampled | 0.00% | 0.00% | 0.00% |
| Import to first preview | 282 ms | 96.4 ms | 98.0 ms |
| Paused after import | 507.9 MiB | 35.5 MiB | 83.2 MiB |
| Play to first frame | 80.9 ms | 54.7 ms | 8.5 ms |
| Playback working set | 503.6 MiB | 172.1 MiB | 163.6 MiB |
| Playback CPU, share of all cores | 0.529% | 1.354% | 0.702% |
| Eight seconds of playback | 239 frames, 0 reported drops | 240 delivered | 241 delivered |
| Repeated seeks, median of 20 | 14.45 ms | 1.34 ms | 1.38 ms |
| Varied positions, median of 20 | 8.5 ms | 75.8 ms | 53.0 ms |
| Forward steps, median of 20 | Unmeasured | 1.47 ms | 3.00 ms |
| Import to encode request, median of three | 73 ms | 51.5 ms | 47.3 ms |
| Import to saved file, median of three | 1.002 s | 1.040 s | 1.046 s |

A final D3D11 confirmation after the timeline changes measured 33.6 MiB idle,
117 ms to first preview, 7.8 ms to start playback, 172 MiB and 0.629% CPU during
playback. The repeated, varied and forward medians were 1.36, 60.72 and 2.71 ms.
The encode request took 47.5 ms and the three exports finished in a median
1.034 s. This extra run used the same fixture and verified DXGI surfaces again.

### Workflow and output verification

With the app already running, the harness imported a new local path and
requested the 20 MB / 480p preset as soon as the editor allowed export. Tauri
used a second Open With launch. The native harness dispatched import directly.
The timer ended at UI completion. Picker interaction, manual editing, clipboard
actions and startup are excluded. All runs used automatic H.264 AMF, original
frame rate, no crop and no normalization.

| Import to finished, ms | Run 1 | Run 2 | Run 3 |
| --- | ---: | ---: | ---: |
| Tauri | 1086 | 981 | 1002 |
| Native software decode | 1040 | 1046 | 1036 |
| Native D3D11 | 1049 | 1032 | 1046 |

All nine files were 18,951,873 bytes. FFprobe reported 720 frames at 854 × 480
and AAC audio. This verifies stream properties and size. Three trials are too
few to attribute a 44 ms gap to either UI. The same external encoder accounts
for most elapsed time.

### Interpretation

- Startup uses fresh profiles on a running OS. Tauri times until Selenium finds
  the export control (346, 346, 347, 347, 310 ms). Native times until the
  initial UI callback (40, 37, 37, 37, 32 ms). Neither is a display paint timer.
- Working set includes child processes and can count shared pages twice.
  CPU sampling divides process CPU-time deltas by elapsed time and 16 processors.
  Sampling at roughly 80–100 ms can miss peaks and short-lived processes.
  Tauri idle sampling starts after discovery at 6.5 seconds. Native uses 2.2–4 s.
- Preview, playback and resource figures use one timed sequence per configuration.
  The previous [pre-decoder comparison](https://github.com/cyroz1/vidcord/blob/1119d73/native/BENCHMARKS.md)
  measured Tauri preview at 161 ms and playback CPU at 0.17%. Individual runs
  vary. The native timing uses texture delivery, which can include the initial
  frame at time zero. Tauri uses HTML readiness and the first frame callback.
  Delivery counts cannot detect compositor drops. FFplay used an SDL dummy sink.
  These tests do not measure audible synchronization.
- The repeated series alternates 28% and 72% of the clip. The varied series uses
  20 distinct positions, including a possible cached playback sample. These
  are discrete seeks spaced by 120 ms, excluding pointer travel. Tauri waits
  for non-seeking current data within 150 ms of target on an animation frame.
  Native waits for the requested texture. Individual D3D11 jumps reached 119 ms.
  A third series advances 100 ms per request. The portable path can read ahead
  in the rawvideo pipe. The earlier per-request FFmpeg implementation took
  77.2 ms on the same forward sequence.
- The D3D11 run verified DXGI surfaces for preview and playback. A separate
  hardware test compared frames at 0, 6.72, 17.28 and 0.5 seconds with FFmpeg
  RGB samples. Mean absolute channel differences ranged from 2.22 to 2.39
  out of 255. The GPU reader holds extra memory while paused to support reuse.

## 4K stress test

On the same Windows PC, the two native paths also processed a 24-second
3840 × 2160 test pattern. Use the fixture command below with 3840x2160,
8 threads and CRF 22. The export preset and test sequence stayed the same.
This extra test compares native decoder choices only.

| Measurement | Native software decode | Native D3D11 |
| --- | ---: | ---: |
| First preview | 151 ms | 133 ms |
| Play to first frame | 86.7 ms | 11.4 ms |
| Playback working set | 295.6 MiB | 285.6 MiB |
| Playback CPU | 2.864% | 0.750% |
| Repeated seeks | 1.33 ms | 1.39 ms |
| Varied positions | 183.9 ms | 99.2 ms |
| Forward steps | 1.54 ms | 4.03 ms |
| Import to encode request | 62.0 ms | 57.3 ms |
| Import to saved file | 4.760 s | 4.755 s |

The hardware run used DXGI surfaces. The longest measured jump took 269 ms.
Each of the six 480p exports had 720 frames and audio, with 16,357,348 bytes
per file. The preview decoder does not control FFmpeg's export-time decoding,
scaling or encoding. Measurements were taken before the final timeline input
changes.

## Renderer decision

An earlier controlled run compared the same egui code with two window and
rendering backends. Both had preview audio disabled. The default software
backend had lower startup, RAM and playback CPU in that run. The comparison
covers these two implementations only.

| Renderer                   | Startup | Idle working set | Playback working set | Playback CPU | Repeated seek |
| -------------------------- | ------: | ---------------: | -------------------: | -----------: | ------------: |
| egui software + softbuffer |   43 ms |         31.5 MiB |            122.3 MiB |        1.18% |       1.35 ms |
| eframe + OpenGL            |  164 ms |        143.7 MiB |            254.4 MiB |        1.41% |       0.77 ms |

The uninstrumented Windows native executable is about 11.3 MiB. The earlier
Tauri 8.0 executable was 5,948,928 bytes and uses a separately installed
WebView2 runtime. Neither binary includes FFmpeg.

## Reproduce from the repository root

Close other vidcord instances before measuring. Install the regular repository
toolchains, system FFmpeg, FFprobe and Python with psutil. On Windows
PowerShell, use a new path for the fixture.

```powershell
ffmpeg -f lavfi -i testsrc2=size=1920x1080:rate=30:duration=24 -f lavfi -i sine=frequency=440:duration=24 -c:v libx264 -threads 4 -crf 20 -preset veryfast -g 60 -pix_fmt yuv420p -c:a aac audit1080.mp4
cargo build --manifest-path native/Cargo.toml --release --locked --features e2e
python native/startup.py native/target/release/vidcord-native.exe
python native/bench.py native/target/release/vidcord-native.exe audit1080.mp4
$env:VIDCORD_SOFTWARE_PREVIEW = "1"
python native/bench.py native/target/release/vidcord-native.exe audit1080.mp4
Remove-Item Env:VIDCORD_SOFTWARE_PREVIEW
$env:VIDCORD_GPU_FIXTURE = (Resolve-Path audit1080.mp4).Path
cargo test --manifest-path native/Cargo.toml --release --locked --features e2e hardware_fixture -- --ignored --nocapture
# Optional OpenGL renderer comparison
cargo build --manifest-path native/Cargo.toml --release --locked --features e2e,glow
python native/bench.py native/target/release/vidcord-native.exe audit1080.mp4
```

The native runner checks its generated files and removes its temporary
directory on exit. Build without features for an ordinary desktop binary.
For the historical WebView comparison, use the [archived harness and build
configuration](https://github.com/cyroz1/vidcord/tree/5fe572369cd8473cd64477eb8f9c381716f30c9e/native)
from the same revision in a separate checkout.
