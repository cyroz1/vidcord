use crate::{
    app::Editor,
    media::{self, Clip, Profile},
};
use egui::{pos2, Context, Event, Modifiers, PointerButton, RawInput};
use serde_json::json;
use std::{
    process::Command,
    time::{Duration, Instant},
};

fn clip() -> Clip {
    Clip::new("source.mp4".into(),json!({"duration":24.0,"display_width":1920,"display_height":1080,"width":1920,"height":1080,"frame_rate":30.0,"bitrate":7265,"audio_tracks":[{},{}]}).into())
}
#[test]
fn bitrate_crop_audio_and_fps_match_source_constraints() {
    let c = clip();
    let p = Profile {
        crop: 2,
        fps: 3,
        merge: false,
        ..Profile::default()
    };
    let o = c.options(&p, 0, "libx264", "out.mp4".into()).unwrap();
    assert_eq!(o.scale_filter.as_deref(), Some("480:480"));
    assert_eq!(o.video_bitrate_k, 6570);
    assert_eq!(o.output_fps, None);
    assert_eq!(o.audio_track_indices, Some(vec![0, 1]));
    let p = Profile {
        size: "NaN".into(),
        ..p
    };
    assert!(c.options(&p, 1, "libx264", "out.mp4".into()).is_err());
}
#[test]
fn keyframe_alignment_cannot_leak_filters() {
    let mut c = clip();
    let p = Profile {
        normalize: true,
        crop: 2,
        fps: 1,
        ..Profile::default()
    };
    assert!(c.options(&p, 2, "libx264", "out.mp4".into()).is_err());
    c.keys = Some(json!({"keyframe_times":[0.,2.,4.,6.]}).into());
    c.trim(2.1, 5.1, true);
    assert_eq!((c.start, c.end), (2., 6.));
    let o = c.options(&p, 2, "libx264", "out.mp4".into()).unwrap();
    assert!(
        o.lossless_trim
            && o.scale_filter.is_none()
            && o.output_fps.is_none()
            && o.crop_aspect_ratio.is_none()
    );
    assert_eq!(o.audio_normalize, Some(false));
}
#[test]
fn queue_paths_do_not_collide() {
    let d = tempfile::tempdir().unwrap();
    let mut used = Default::default();
    std::fs::write(d.path().join("source-vidcord.mp4"), b"existing").unwrap();
    for i in [1, 2] {
        let p = media::unique(&clip().path, d.path(), "mp4", &mut used);
        assert!(p.ends_with(format!("source-vidcord-{i}.mp4")));
    }
}
#[test]
fn persisted_controls_must_be_in_range() {
    assert!(!Profile {
        target: 20,
        ..Profile::default()
    }
    .valid());
    let p = Profile::default();
    assert!(serde_json::from_str::<Profile>(&serde_json::to_string(&p).unwrap()).unwrap() == p);
}
fn frame(e: &mut Editor, events: Vec<Event>) {
    let ctx = e.app.1.clone();
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            pos2(0., 0.),
            egui::vec2(578., 869.),
        )),
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| e.draw(ui));
    assert!(output.shapes.len() > 40);
}
fn click(e: &mut Editor, x: f32, y: f32) {
    let pos = pos2(x, y);
    frame(e, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            e,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
}
#[test]
fn reference_layout_routes_mode_and_audio_clicks() {
    let mut e = Editor::new(Context::default());
    frame(&mut e, vec![]);
    for (i, x) in [(1, 182.), (2, 289.), (3, 398.), (0, 74.), (0, 500.)] {
        click(&mut e, x, 134.);
        assert_eq!(e.mode, i);
    }
    click(&mut e, 518., 203.);
    assert!(e.prefs.current.mute);
    click(&mut e, 548., 203.);
    assert!(e.prefs.current.normalize);
}
fn wait(e: &mut Editor, condition: impl Fn(&Editor) -> bool) {
    let started = Instant::now();
    while !condition(e) {
        assert!(
            started.elapsed() < Duration::from_secs(40),
            "timeout: {:?}",
            e.notice
        );
        std::thread::sleep(Duration::from_millis(10));
        e.tick();
    }
}
#[test]
#[ignore = "requires system FFmpeg and FFprobe"]
fn native_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let first = root.join("first.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30:duration=3",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=3",
            "-c:v",
            "libx264",
            "-g",
            "30",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac"
        ])
        .arg(&first)
        .status()
        .unwrap()
        .success());
    let mut e = Editor::new(Context::default());
    e.prefs.current = Profile {
        encoder: "libx264".into(),
        action: 2,
        destination: 1,
        ..Profile::default()
    };
    e.load(vec![first.clone()], false);
    wait(&mut e, |e| e.ready() && e.preview.texture.is_some());
    e.toggle();
    wait(&mut e, |e| e.preview.rendered >= 4);
    e.seek(1., false);
    e.seek(2., false);
    wait(&mut e, |e| e.preview.last_frame == Some(2.));
    let png = crate::preview::snapshot(&e.clips[0], 1.).unwrap();
    assert_eq!(image::load_from_memory(&png).unwrap().width(), 320);
    for (mode, x, ext) in [
        (0, 74., "mp4"),
        (1, 181., "mp4"),
        (2, 289., "mp4"),
        (3, 398., "gif"),
        (3, 398., "webp"),
        (4, 502., "mp4"),
    ] {
        if mode == 4 {
            let second = root.join("second.mp4");
            std::fs::copy(&first, &second).unwrap();
            e.load(vec![first.clone(), second], false);
            wait(&mut e, |e| e.ready() && e.mode == 4);
        }
        click(&mut e, x, 134.);
        assert_eq!(e.mode, mode);
        wait(&mut e, Editor::ready);
        if mode == 2 {
            e.clips[0].trim(0.1, 1.8, true);
            assert_eq!(e.clips[0].end, 2.)
        }
        if ext == "webp" {
            e.prefs.current.format = 1
        }
        click(&mut e, 272., if mode == 4 { 698. } else { 787. });
        if mode == 0 {
            assert_eq!(e.panel, "Keep original quality?");
            e.panel.clear();
            e.export()
        }
        assert!(e.busy, "export click ignored in mode {mode}");
        wait(&mut e, |e| !e.busy);
        let file = root.join(format!("first-vidcord.{ext}"));
        assert!(file.exists(), "{mode}: {:?}", e.notice);
        let result = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=codec_name",
                "-of",
                "csv=p=0",
            ])
            .arg(&file)
            .output()
            .unwrap();
        assert!(
            result.status.success() && !result.stdout.is_empty(),
            "{mode}"
        );
        if ext == "mp4" {
            assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "h264")
        }
        if mode == 4 {
            assert!(root.join("second-vidcord.mp4").exists())
        }
        std::fs::remove_file(file).unwrap();
    }
}
