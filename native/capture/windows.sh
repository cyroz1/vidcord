#!/bin/bash
# Run from native/ after building the e2e binary. Keep fixtures out of the bundle.
set -euo pipefail
root="$PWD"
output="$root/target/captures"
mkdir -p "$output"
work=$(mktemp -d)
pid=
cleanup() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
cd "$work"
clang -fobjc-arc -dynamiclib -framework Cocoa -framework CoreGraphics \
  "$root/capture/capture.m" -o capture.dylib
ffmpeg -v error -loop 1 -i "$root/capture/lake.png" -f lavfi -i anullsrc=r=48000:cl=stereo \
  -vf "scale=1920:1080,setsar=1" -t 24 -pix_fmt yuv420p -g 50 -c:v libx264 -preset ultrafast -crf 14 -c:a aac "Alpine Lake.mp4"
cp "Alpine Lake.mp4" "Morning Light.mp4"
cp "Alpine Lake.mp4" "Canoe Trip.mp4"
modes=(compress advanced losslesstrim gif batch empty)
for theme in dark light; do
  for mode in "${!modes[@]}"; do
    name="$theme-${modes[$mode]}"
    echo "Capturing $name"
    set -- "Alpine Lake.mp4"
    if [[ "$mode" == 4 ]]; then set -- "$@" "Morning Light.mp4" "Canoe Trip.mp4"; fi
    if [[ "$mode" == 5 ]]; then set --; fi
    VIDCORD_CAPTURE_PATH="$work/$name.png" VIDCORD_CAPTURE_MODE="$mode" VIDCORD_CAPTURE_THEME="$theme" \
      DYLD_INSERT_LIBRARIES="$work/capture.dylib" "$root/target/release/vidcord-native" "$@" &
    pid=$!
    for n in {1..150}; do
      if [[ -s "$name.png" ]]; then break; fi
      kill -0 "$pid"
      sleep 0.1
    done
    test -s "$name.png"
    kill "$pid"
    wait "$pid" 2>/dev/null || true
    pid=
    ffmpeg -v error -xerror -i "$name.png" -frames:v 1 -f null -
    mv "$name.png" "$output/"
  done
done
