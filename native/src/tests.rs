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
    assert_eq!(o.video_bitrate_k, 6698);
    assert_eq!(o.output_fps, None);
    assert_eq!(o.audio_track_indices, Some(vec![0]));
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
fn seek_uses_video_ticks_without_moving_lossless_boundaries() {
    let mut c = clip();
    std::sync::Arc::make_mut(&mut c.data)["time_base"] = json!(1. / 60.);
    assert_eq!(c.video_seek(0.), 0.);
    assert_eq!(c.video_seek(6.72), 404. / 60.);
    assert_eq!(c.video_seek(6.733334), 404. / 60.);
    c.trim(6.72, 9.72, false);
    let opts = |c: &Clip, mode| {
        c.options(&Profile::default(), mode, "libx264", "out.mp4".into())
            .unwrap()
    };
    let standard = opts(&c, 0);
    assert_eq!(standard.start_time, 404. / 60.);
    assert!((standard.end_time - standard.start_time - 3.).abs() < 1e-8);
    c.keys = Some(json!({"keyframe_times":[0.,6.72,9.72]}).into());
    assert_eq!(opts(&c, 2).start_time, 6.72);
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn batch_plans_distinct_names_for_case_variants() {
    let dir = tempfile::tempdir().unwrap();
    let mut used = Default::default();
    for (input, expected) in [
        ("A/Clip.mp4", "Clip-vidcord.mp4"),
        ("B/clip.mkv", "clip-vidcord-1.mp4"),
    ] {
        let path = media::unique(input.as_ref(), dir.path(), "mp4", &mut used);
        assert!(path.ends_with(expected));
        std::fs::File::create_new(path).unwrap();
    }
}

#[test]
fn queue_paths_do_not_collide() {
    let d = tempfile::tempdir().unwrap();
    let mut used = Default::default();
    std::fs::write(d.path().join("source-vidcord.mp4"), b"existing").unwrap();
    std::fs::write(d.path().join("source-vidcord-3.mp4"), b"existing").unwrap();
    for i in [1, 2, 4, 5] {
        let p = media::unique(&clip().path, d.path(), "mp4", &mut used);
        assert!(p.ends_with(format!("source-vidcord-{i}.mp4")));
    }
}
#[test]
fn appending_a_batch_keeps_existing_trims_and_selection_order() {
    let mut editor = Editor::new(Context::default());
    editor.mode = 4;
    let mut first = clip();
    first.start = 2.;
    editor.clips.push(first.clone());
    editor.app.send(crate::events::Event::Imported(
        0, // A fresh editor has no earlier import generation.
        vec![
            ("second.mp4".into(), first.data.clone()),
            (first.path.clone(), first.data.clone()),
            ("third.mp4".into(), first.data),
        ],
        String::new(),
        None,
    ));
    editor.tick();
    assert_eq!(editor.clips.len(), 3);
    assert_eq!(editor.clips[0].start, 2.);
    assert_eq!(editor.clips[1].name(), "second.mp4");
    assert_eq!(editor.clips[2].name(), "third.mp4");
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
fn trim_shortcuts_use_modifiers_at_keydown() {
    let mut editor = Editor::new(Context::default());
    editor.clips.push(clip());
    frame(&mut editor, vec![]);
    editor.clips[0].trim(3., 18., false);
    for (shift, expected) in [(false, 0.), (true, 3.)] {
        frame(
            &mut editor,
            vec![Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers {
                    command: true,
                    shift,
                    ..Default::default()
                },
            }],
        );
        assert_eq!(editor.clips[0].start, expected);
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
    click(&mut e, 492., 203.);
    assert!(e.prefs.current.mute);
    click(&mut e, 540., 203.);
    assert!(e.prefs.current.normalize);
}
fn wait(e: &mut Editor, condition: impl Fn(&Editor) -> bool) {
    let started = Instant::now();
    while !condition(e) {
        assert!(
            started.elapsed() < Duration::from_secs(40),
            "timeout: {:?}",
            e.notices
        );
        std::thread::sleep(Duration::from_millis(10));
        e.tick();
    }
}
#[test]
#[ignore = "requires system FFmpeg and FFprobe"]
fn native_round_trip() {
    let _media = crate::ffmpeg::media_test_guard();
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
            "-video_track_timescale",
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
    e.discover_in_background();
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
    // Force the portable route, including reuse of its forward-only pipe.
    let mut portable = e.clips[0].clone();
    std::sync::Arc::make_mut(&mut portable.data)["pix_fmt"] = json!("unknown");
    e.preview.reset();
    for position in [0., 0.1, 0.2, 0.3, 0.4] {
        e.preview
            .request(&e.app.1, &portable, position, false, false);
        wait(&mut e, |e| e.preview.last_frame == Some(position));
        assert!(!e.preview.hardware)
    }
    // Replace in-flight launches before polling. Only the release may publish.
    e.preview.reset();
    for position in [1.2, 0.8, 1.6, 1.7] {
        e.preview
            .request(&e.app.1, &portable, position, false, false);
    }
    e.preview.release(&e.app.1, &portable, 0.5);
    wait(&mut e, |e| e.preview.last_frame == Some(0.5));
    assert_eq!(e.preview.rendered, 1);
    assert!(
        !crate::preview::snapshot(&e.clips[0], e.clips[0].duration, None, false)
            .unwrap()
            .is_empty()
    );
    let png = crate::preview::snapshot(&e.clips[0], 1., None, false).unwrap();
    assert_eq!(image::load_from_memory(&png).unwrap().width(), 320);
    let copied = crate::preview::snapshot(&e.clips[0], 1., None, true).unwrap();
    assert_eq!(
        image::load_from_memory(&png).unwrap().into_rgba8(),
        image::load_from_memory(&copied).unwrap().into_rgba8()
    );
    // On a coarse 1/30 time base, nearest-tick rounding used to save frame 30.
    let between = crate::preview::snapshot(&e.clips[0], 1.006, None, false).unwrap();
    let next = crate::preview::snapshot(&e.clips[0], 31. / 30., None, false).unwrap();
    assert!(between == next && between != png);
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
            let broken = root.join("broken.mp4");
            std::fs::write(&broken, b"invalid").unwrap();
            e.load(vec![first.clone(), broken, second], false);
            wait(&mut e, |e| e.ready() && e.mode == 4);
            assert_eq!(e.clips.len(), 2);
            assert_eq!(e.clips[0].path, first);
            assert!(e.notices.last().unwrap().0.contains("1 unreadable"));
        }
        click(&mut e, x, 134.);
        assert_eq!(
            e.mode, mode,
            "panel={} busy={} notice={:?}",
            e.panel, e.busy, e.notices
        );
        wait(&mut e, Editor::ready);
        if mode == 2 {
            e.clips[0].trim(0.1, 1.8, true);
            assert_eq!(e.clips[0].end, 2.)
        }
        if ext == "webp" {
            e.prefs.current.format = 1
        }
        click(&mut e, 272., 787.);
        if mode == 0 {
            assert_eq!(e.panel, "Keep original quality?");
            e.panel.clear();
            e.clips[0].trim(0.006, 2.006, false);
            e.export()
        }
        if ext == "webp" && e.needs_webp_setup() {
            assert_eq!(e.panel, "FFmpeg setup");
            assert!(!e.busy);
            assert!(!crate::ffmpeg::supports_video_encoder("libwebp_anim").unwrap());
            e.panel.clear();
            continue;
        }
        assert!(e.busy, "export click ignored for {ext} in mode {mode}");
        wait(&mut e, |e| !e.busy);
        let file = root.join(format!("first-vidcord.{ext}"));
        assert!(file.exists(), "{mode}: {:?}", e.notices);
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
        let codec = String::from_utf8_lossy(&result.stdout);
        match ext {
            "mp4" => assert_eq!(codec.trim(), "h264"),
            "webp" => assert!(matches!(codec.trim(), "webp" | "webp_anim"), "{codec}"),
            _ => assert_eq!(codec.trim(), ext),
        }
        if mode == 0 {
            let packets = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-select_streams",
                    "v:0",
                    "-count_packets",
                    "-show_entries",
                    "stream=nb_read_packets",
                    "-of",
                    "csv=p=0",
                ])
                .arg(&file)
                .output()
                .unwrap();
            assert!(packets.status.success());
            assert_eq!(String::from_utf8_lossy(&packets.stdout).trim(), "60");
            e.clips[0].trim(0., 3., false);
        }
        if mode == 4 {
            let second = root.join("second-vidcord.mp4");
            assert!(second.exists());
            assert!(e.clips.iter().all(|c| c.phase == "completed"));
            std::fs::remove_file(&second).unwrap();
            e.clips[1].set_result("failed", "Encode failed");
            click(&mut e, 489., 470.);
            assert!(e.busy, "Retry button ignored");
            wait(&mut e, |e| !e.busy);
            assert!(second.exists());
            assert!(e.clips.iter().all(|c| c.phase == "completed"));
            assert!(!root.join("first-vidcord-1.mp4").exists());
        }
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn lossless_offer_and_history_follow_the_current_clip() {
    let mut c = clip();
    let mut p = Profile::default();
    assert_eq!(c.copy_offer(&p, 0), None);
    p.target = 1;
    assert_eq!(c.copy_offer(&p, 0), None);
    p.size = "50".into();
    c.automatic_audio = false;
    c.tracks = vec![0, 1];
    assert_eq!(c.copy_offer(&p, 1), Some(50.0));
    c.tracks.pop();
    assert_eq!(c.copy_offer(&p, 1), None);
    assert_eq!(c.copy_offer(&p, 0), None);
    c.trim(1.3, 4.1, false);
    c.keys = Some(json!({"keyframe_times":[0.,2.,4.,6.]}).into());
    c.align_to_keyframes();
    assert_eq!((c.start, c.end), (0., 6.));
    assert!(c.history.is_empty() && c.redo.is_empty());
}

#[test]
fn cancellation_before_launch_creates_no_files() {
    let d = tempfile::tempdir().unwrap();
    let profile = Profile {
        destination: 3,
        folder: d.path().to_owned(),
        ..Profile::default()
    };
    let (tx, _) = std::sync::mpsc::channel();
    let (cancel, aborted) = tokio::sync::oneshot::channel();
    cancel.send(()).unwrap();
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(media::export(
            crate::events::AppHandle(tx, Context::default()),
            vec![(0, clip())],
            0,
            profile,
            "libx264".into(),
            aborted,
        ));
    assert_eq!(result.unwrap_err(), "Cancelled");
    assert_eq!(d.path().read_dir().unwrap().count(), 0);
}

// Compare flat styling with native captures and foreground placement with
// the 8.0 client. Ignore video, font rasterization and decorative highlights.
#[test]
fn windows_reference_layout() {
    use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
    let ctx = Context::default();
    let mut e = Editor::new(ctx.clone());
    ctx.set_theme(egui::Theme::Dark);
    e.clips.push(clip());
    e.clips[0].keys = Some(json!({"keyframe_times":[0.,2.,4.,6.]}).into());
    let mut painter = EguiSoftwareRender::new(ColorFieldOrder::Rgba).with_caching(false);
    e.preview.texture = Some(ctx.load_texture(
        "corner test",
        egui::ColorImage::filled([160, 90], egui::Color32::WHITE),
        Default::default(),
    ));
    for (mode, name, h) in [
        (0, "compress", 869),
        (1, "advanced", 869),
        (2, "losslesstrim", 869),
        (3, "gif", 869),
        (4, "batch", 769),
    ] {
        e.mode = mode;
        if mode == 4 {
            e.clips.push(clip())
        }
        let reference = image::open(format!(
            "{}/screenshots/tauri-{name}.png",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
        .into_rgb8();
        let native = image::open(format!(
            "{}/screenshots/native-{name}.png",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
        .into_rgb8();
        assert_eq!(native.dimensions(), (578, h as u32));
        let h = 869;
        let mut moved = 0;
        let mut pixels = vec![[0; 4]; 578 * h];
        let mut buffer = BufferMutRef::new(&mut pixels, 578, h);
        for _ in 0..3 {
            let mut raw = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    pos2(0., 0.),
                    egui::vec2(578., h as f32),
                )),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(1.25);
            let frame = ctx.run_ui(raw, |ui| e.draw(ui));
            let shapes = ctx.tessellate(frame.shapes, frame.pixels_per_point);
            painter.render(
                &mut buffer,
                &shapes,
                &frame.textures_delta,
                frame.pixels_per_point,
            );
        }
        if mode != 4 {
            for x in [20, 557] {
                for y in [232, 532] {
                    assert!(
                        pixels[578 * y + x][0] < 120,
                        "preview extends past corner at {x},{y}"
                    );
                }
            }
            assert!(pixels[578 * 245 + 40][0] > 220, "missing bright video");
        }
        let mut measured = 0;
        let mut different = 0;
        for (x, y, p) in reference.enumerate_pixels() {
            if y >= native.height() || (mode != 4 && (225..534).contains(&y)) {
                continue;
            }
            // Original batch reference used a 100-point shorter, paginated queue.
            let new_y = if mode == 4 && y >= 503 { y + 100 } else { y };
            let pixel = pixels[(578 * new_y + x) as usize];
            measured += 1;
            let foreground = |rgb: &[u8]| rgb[..3].iter().any(|v| *v > 120);
            moved += usize::from(foreground(&pixel) != foreground(&p.0));
            let flat = native.get_pixel(x, y);
            if (0..3).any(|k| pixel[k].abs_diff(flat[k]) > 40) {
                different += 1;
            }
        }
        let fraction = different as f64 / measured as f64;
        println!("{name} differing client pixels {:.1}%", 100. * fraction);
        let shift = moved as f64 / measured as f64;
        println!("{name} foreground mismatch {:.1}%", 100. * shift);
        assert!(shift < 0.10, "{name} diverges from 8.0");
        assert!(fraction < 0.12, "{name} layout changed");
        assert!(
            pixels[578 * (h - 78) + 80][2] > 200,
            "missing blue export button in {name}"
        );
    }
}

#[test]
fn control_gaps_and_hit_targets_scale_with_the_window() {
    use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
    let ctx = Context::default();
    let mut e = Editor::new(ctx.clone());
    ctx.set_theme(egui::Theme::Dark);
    e.clips.push(clip());
    let mut painter = EguiSoftwareRender::new(ColorFieldOrder::Rgba).with_caching(false);
    for dpi in [1.0_f32, 1.25, 1.5, 2.0] {
        let scale = dpi * 0.8;
        let w = (578. * scale).round() as usize;
        let h = (869. * scale).round() as usize;
        let mut pixels = vec![[0; 4]; w * h];
        let mut buffer = BufferMutRef::new(&mut pixels, w, h);
        for _ in 0..3 {
            let mut raw = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    pos2(0., 0.),
                    egui::vec2(w as f32 / scale, h as f32 / scale),
                )),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpi);
            let out = ctx.run_ui(raw, |ui| e.draw(ui));
            let shapes = ctx.tessellate(out.shapes, out.pixels_per_point);
            painter.render(
                &mut buffer,
                &shapes,
                &out.textures_delta,
                out.pixels_per_point,
            );
        }
        let at = |x: f32, y: f32| {
            pixels[(y * scale).round() as usize * w + (x * scale).round() as usize]
        };
        // Check actual ink bounds, not just the centers of font line boxes.
        #[cfg(windows)]
        for (name, left, right, y) in [
            ("Advanced", 140., 220., 134.),
            ("Off", 132., 166., 203.),
            ("Downloads", 26., 176., 719.),
            ("Export", 116., 488., 793.),
        ] {
            let mut rows =
                (((y - 13.) * scale) as usize..((y + 13.) * scale) as usize).filter(|row| {
                    ((left * scale) as usize..(right * scale) as usize)
                        .any(|x| pixels[row * w + x][1] > 135)
                });
            let top = rows.next().expect("visible text");
            let bottom = rows.next_back().unwrap_or(top);
            let offset = (top + bottom + 1) as f32 / 2. - y * scale;
            println!("{name} at {dpi} offset {offset}");
            assert!(
                offset.abs() <= 1.25 * scale + 0.5,
                "{name} at {dpi} offset {offset}"
            );
        }
        for gap in [142., 214., 304., 468., 516.] {
            assert_eq!(
                at(gap, 204.),
                at(4., 204.),
                "field gap at {gap}, scale {dpi}"
            );
            assert_ne!(
                at(gap + 9., 188.),
                at(4., 188.),
                "field at {gap}, scale {dpi}"
            );
        }
        for x in [40., 540.] {
            assert!(at(x, 793.)[2] > 200, "button clipped at scale {dpi}");
        }
        assert_ne!(
            at(410., 830.),
            at(4., 830.),
            "footer clipped at scale {dpi}"
        );
    }
}

#[test]
fn migration_resolves_preset_encoders_from_the_shared_79_cache() {
    let prefs = crate::app::Preferences::migrate(&json!({
        "encoder_capabilities": [
            {"label":"CPU", "name":"libx264"},
            {"label":"NVIDIA", "name":"h264_nvenc"}
        ],
        "encoder_label":"NVIDIA", "encoder_index":0,
        "presets":[
            {"name":"Software","settings":{"encoder_label":"CPU","encoder_index":1}},
            {"name":"Renamed","settings":{"encoder_label":"Old label","encoder_index":9}},
            {"name":"Auto","settings":{"encoder_label":"","encoder_index":1}}
        ]
    }));
    assert_eq!(prefs.current.encoder, "h264_nvenc");
    assert_eq!(prefs.presets["Software"].encoder, "libx264");
    assert_eq!(prefs.presets["Renamed"].encoder, "h264_nvenc");
    assert!(prefs.presets["Auto"].encoder.is_empty());
}

#[test]
fn settings_migration_preserves_target_indices_and_preset_mode() {
    for (i, target) in [0, 0, 1, 2, 3, 4].iter().enumerate() {
        let p = crate::app::Preferences::migrate(
            &json!({"quality_index":i,"lossless_mode":false,"fps_option":"60","output_destination":"source","completion_action":"reveal","presets":[{"name":"web","settings":{"gif_mode":true,"gif_output_format":"webp","gif_target_mb":20}}]}),
        );
        assert_eq!(p.current.target, *target);
        assert_eq!(p.current.mode, 0);
        assert_eq!(p.current.fps, 3);
        let web = &p.presets["web"];
        assert_eq!(
            (
                web.mode,
                web.format,
                web.gif_size,
                web.destination,
                web.action
            ),
            (3, 1, 2, 1, 1)
        );
    }
}

#[test]
fn batch_controls_never_trim_a_clip_below_one_second() {
    let p = Profile {
        batch_start: 2.,
        batch_end: 6.,
        ..Profile::default()
    };
    assert_eq!(p.batch_range(24.), (2., 18.));
    assert_eq!(p.batch_range(5.), (1., 2.));
    assert_eq!(p.batch_range(0.5), (0., 0.5));
}
#[test]
fn publication_replaces_only_an_explicit_save_target() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("video.mp4");
    let dst = dir.path().join("saved.mp4");
    std::fs::write(&src, b"first").unwrap();
    media::publish(&src, &dst, None).unwrap();
    let other = dir.path().join("other.mp4");
    std::fs::write(&other, b"second").unwrap();
    assert!(media::publish(&other, &dst, None).is_err());
    assert_eq!(std::fs::read(&dst).unwrap(), b"first");
    let original = dst.with_extension("original");
    std::fs::write(&original, b"input").unwrap();
    media::publish(&other, &dst, Some(&original)).unwrap();
    assert_eq!(std::fs::read(&dst).unwrap(), b"second");
}

#[test]
fn clock_labels_round_and_accept_long_minute_inputs() {
    use crate::ui::{timeline_label, timeline_seconds};
    assert_eq!(timeline_label(3599.99, true), "1:00:00.0");
    assert_eq!(timeline_seconds("75:30.5"), Some(4530.5));
    assert_eq!(timeline_seconds("1:15:30.5"), Some(4530.5));
    assert_eq!(timeline_seconds("12.7s"), Some(12.7));
    for bad in ["NaN", "-1", "1.5:20", "1:60:00", "24:60", "1::3", "1:2:3:4"] {
        assert!(timeline_seconds(bad).is_none())
    }
}

#[test]
fn timeline_wheel_zooms_around_selection_and_pans() {
    let mut editor = Editor::new(Context::default());
    editor.clips.push(clip());
    frame(&mut editor, vec![]);
    let wheel = |ctrl, delta| {
        vec![
            Event::PointerMoved(pos2(274., 638.)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                delta: egui::vec2(0., delta),
                modifiers: Modifiers {
                    ctrl,
                    ..Default::default()
                },
            },
        ]
    };
    frame(&mut editor, wheel(true, 20.));
    assert!((editor.zoom - 1.15).abs() < 0.001);
    assert_eq!(editor.timeline_center, Some(12.));
    frame(&mut editor, wheel(false, -20.));
    assert!(editor.timeline_center.unwrap() > 12.);
    assert_eq!(editor.clips[0].start, 0.);
    assert_eq!(editor.clips[0].end, 24.);
}

#[test]
fn cancelled_output_can_be_retried_without_touching_other_rows() {
    use media::{select_batch, BatchSelection::*};
    let mut clips = vec![clip(); 4];
    clips[0].set_result("completed", "");
    clips[1].set_result("failed", "bad input");
    clips[2].set_result("completed", "");
    clips[2].batch_result(false, true, "Removed".into());
    assert_eq!(clips[2].progress, 0);
    assert_eq!(clips[2].detail, "Removed");
    assert!(select_batch(&mut clips, Retry(0)).is_empty());
    let retry = select_batch(&mut clips, Retry(2));
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].0, 2);
    assert_eq!(clips[1].detail, "bad input");
    assert_eq!(clips[2].phase, "Queued");
    clips[2].set_result("cancelled", "");
    assert_eq!(
        select_batch(&mut clips, RetryAll)
            .iter()
            .map(|v| v.0)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(clips[0].progress, 100);
    assert_eq!(select_batch(&mut clips, All).len(), 4);
}

#[test]
fn reports_actual_size_change() {
    assert!(media::size_summary(4000000, 1000000).ends_with("1.00 MB · 75.0% smaller"));
    assert!(media::size_summary(10, 11).ends_with("10.0% larger"));
    assert!(!media::size_summary(0, 10).contains('%'));
}

#[test]
fn snapshot_replaces_only_the_selected_png() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("in.png");
    let dst = dir.path().join("snapshot.PNG");
    std::fs::write(&src, b"source").unwrap();
    std::fs::write(&dst, b"old").unwrap();
    let mut c = clip();
    c.path = src.clone();
    let p = Profile {
        destination: 2,
        ..Profile::default()
    };
    let save = |path: &std::path::Path, bytes: &[u8]| {
        media::save_snapshot(&c, &p, Some(path.into()), bytes)
    };
    assert!(save(&src, b"replacement").is_err());
    assert!(save(&dst.with_extension("mp4"), b"replacement").is_err());
    save(&dst, b"new").unwrap();
    assert_eq!(std::fs::read(src).unwrap(), b"source");
    assert_eq!(std::fs::read(dst).unwrap(), b"new");
    assert_eq!(dir.path().read_dir().unwrap().count(), 2);
}

#[test]
fn automatic_snapshots_use_profile_and_preserve_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let custom = tempfile::tempdir().unwrap();
    let mut c = clip();
    c.path = dir.path().join("clip.mp4");
    let mut p = Profile {
        destination: 1,
        folder: custom.path().into(),
        crop: 2,
        ..Profile::default()
    };
    assert_eq!(c.crop(&p, 0), Some("1:1"));
    assert_eq!(c.crop(&p, 2), None);
    let first = media::save_snapshot(&c, &p, None, b"first").unwrap();
    assert_eq!(first, dir.path().join("clip-vidcord.png"));
    assert_ne!(
        media::save_snapshot(&c, &p, None, b"second").unwrap(),
        first
    );
    assert_eq!(std::fs::read(first).unwrap(), b"first");
    p.destination = 3;
    assert_eq!(
        media::save_snapshot(&c, &p, None, b"custom")
            .unwrap()
            .parent(),
        Some(custom.path())
    );
}

#[test]
fn hdr_preview_skips_incomplete_color_tags() {
    assert!(!crate::compression::can_preview_hdr(
        &json!({"color_transfer":"smpte2084"})
    ));
    assert!(!crate::compression::can_preview_hdr(
        &json!({"color_transfer":"bt709","color_primaries":"bt2020","color_space":"bt2020nc"})
    ));
}

#[test]
#[ignore = "requires VIDCORD_HDR_FIXTURE and FFmpeg with zscale and tonemap"]
fn hdr_preview_and_snapshot() {
    let _media = crate::ffmpeg::media_test_guard();
    let Some(path) = std::env::var_os("VIDCORD_HDR_FIXTURE") else {
        return;
    };
    let mut e = Editor::new(Context::default());
    e.load(vec![path.into()], false);
    wait(&mut e, Editor::ready);
    assert_eq!(e.clips[0].data["tone_map_preview"], true);
    wait(&mut e, |e| e.preview.rendered > 0 || e.preview.error);
    assert!(!e.preview.error);
    let c = &e.clips[0];
    assert!(
        !crate::preview::snapshot(&e.clips[0], e.clips[0].duration, None, false)
            .unwrap()
            .is_empty()
    );
    let png = crate::preview::snapshot(c, 0., None, false).unwrap();
    let image = image::load_from_memory(&png).unwrap();
    assert_eq!(image.width() as u64, c.data["width"]);
    assert_eq!(image.height() as u64, c.data["height"]);
    let mut raw = c.clone();
    std::sync::Arc::make_mut(&mut raw.data)["tone_map_preview"] = false.into();
    let original = crate::preview::snapshot(&raw, 0., None, false).unwrap();
    assert_ne!(
        image.to_rgb8(),
        image::load_from_memory(&original).unwrap().to_rgb8()
    );
}

#[test]
#[ignore = "requires FFmpeg and FFprobe"]
fn variable_rate_playback_and_steps() {
    let _media = crate::ffmpeg::media_test_guard();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("variable.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25:duration=2",
            "-vf",
            "select='not(mod(n,4))+eq(mod(n,4),1)'",
            "-fps_mode",
            "vfr",
            "-c:v",
            "libx264",
            "-bf",
            "2"
        ])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    let mut e = Editor::new(Context::default());
    e.load(vec![path], false);
    wait(&mut e, |e| e.ready() && e.preview.rendered > 0);
    e.prefs.current.destination = 1;
    e.prefs.current.action = 2;
    e.prefs.current.crop = 2;
    e.snapshot(false);
    wait(&mut e, |e| !e.capturing);
    assert_eq!(
        image::image_dimensions(dir.path().join("variable-vidcord.png")).unwrap(),
        (180, 180)
    );
    for (delta, want) in [(1, 0.04), (1, 0.16), (1, 0.20), (-1, 0.16), (-1, 0.04)] {
        e.preview.step(&e.app.1, &e.clips[0], delta);
        wait(&mut e, |e| !e.preview.pending());
        assert!(!e.preview.error);
        assert!(
            (e.preview.at - want).abs() < 0.00001,
            "{} != {}",
            e.preview.at,
            want
        );
    }
    // Exercise the portable rawvideo pipe even on machines with D3D11.
    std::sync::Arc::make_mut(&mut e.clips[0].data)["pix_fmt"] = json!("portable");
    e.preview.reset();
    // Observe every due frame before allowing the next one to replace it.
    // The slow-paint test separately exercises real-time frame coalescing.
    let collect = |e: &mut Editor, from: f64| {
        let (ack, rx) = std::sync::mpsc::sync_channel(1);
        e.preview.frame_ack = Some(rx);
        e.seek(from, true);
        let mut seen = vec![];
        let start = Instant::now();
        while e.preview.playing && start.elapsed() < Duration::from_secs(5) {
            e.tick();
            if let Some(t) = e.preview.last_frame {
                if seen.last() != Some(&t) {
                    seen.push(t);
                    ack.try_send(()).unwrap();
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!e.preview.error && !e.preview.playing);
        (seen, start.elapsed())
    };
    let (seen, elapsed) = collect(&mut e, 0.);
    assert_eq!(seen.len(), 26, "{seen:?}");
    for (i, t) in seen.iter().enumerate() {
        let source_index = 4 * (i / 2) + i % 2;
        assert!((*t - source_index as f64 / 25.).abs() < 0.00001, "{seen:?}");
    }
    assert!(elapsed >= Duration::from_millis(1900));

    e.preview.step(&e.app.1, &e.clips[0], -1);
    wait(&mut e, |e| !e.preview.pending());
    assert!((e.preview.at - 1.96).abs() < 0.00001);

    // A 120 fps source should retain every other original timestamp on
    // the portable preview path, including when playback starts mid-clip.
    let fast = dir.path().join("fast.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=120:duration=1",
            "-c:v",
            "libx264",
        ])
        .arg(&fast)
        .status()
        .unwrap()
        .success());
    e.load(vec![fast], false);
    wait(&mut e, |e| e.ready() && e.preview.rendered > 0);
    assert_eq!(e.clips[0].fps(), 120.);
    std::sync::Arc::make_mut(&mut e.clips[0].data)["pix_fmt"] = json!("portable");
    e.preview.reset();
    let (seen, _) = collect(&mut e, 0.5);
    assert_eq!(e.preview.rendered, 30);
    assert_eq!(seen.len(), 30, "{seen:?}");
    for (i, t) in seen.iter().enumerate() {
        assert!((*t - (i + 30) as f64 / 60.).abs() < 0.00001, "{seen:?}");
    }
    assert!((e.preview.last_frame.unwrap() - 59. / 60.).abs() < 0.00001);
}

#[test]
fn empty_editor_labels_file_and_folder_pickers_separately() {
    let ctx = Context::default();
    let mut editor = Editor::new(ctx.clone());
    ctx.enable_accesskit();
    let output = ctx.run_ui(RawInput::default(), |ui| editor.draw(ui));
    let tree = accesskit_unix::translate(output.platform_output.accesskit_update.unwrap()).unwrap();
    for label in ["Choose video files", "Browse File", "Add folder"] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some(label)),
            "missing {label}"
        );
    }
}

#[test]
fn screen_reader_tree_names_controls_and_timeline() {
    let ctx = Context::default();
    let mut editor = Editor::new(ctx.clone());
    editor.clips.push(clip());
    ctx.enable_accesskit();
    let output = ctx.run_ui(RawInput::default(), |ui| editor.draw(ui));
    let tree = accesskit_unix::translate(output.platform_output.accesskit_update.unwrap()).unwrap();
    for name in [
        "Add folder",
        "Play video",
        "Playhead in seconds",
        "Trim start",
        "Trim end",
        "Set trim start",
        "Save to",
        "Normalize audio",
        "Feedback",
    ] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some(name)),
            "missing {name}"
        );
    }
}

#[test]
fn audio_selection_and_trim_drag_are_mode_specific() {
    let mut c = clip();
    std::sync::Arc::make_mut(&mut c.data)["audio_tracks"] =
        json!([{"bitrate_kbps":100,"duration":1},{"bitrate_kbps":120,"duration":1}]);
    c.automatic_audio = false;
    c.tracks = vec![0];
    assert_eq!(c.preview_track(0), Some(1));
    assert_eq!(c.preview_track(3), None);
    for (mode, track) in [(0, 1), (1, 0), (4, 1)] {
        let options = c
            .options(&Profile::default(), mode, "libx264", "test.mp4".into())
            .unwrap();
        assert_eq!(options.audio_track_indices, Some(vec![track]));
    }
    std::sync::Arc::make_mut(&mut c.data)["audio_tracks"][1]["bitrate_kbps"] = json!(119);
    assert_eq!(c.standard_track(), Some(0));
    assert!(c.matches_crop(1));
    assert_eq!(c.trim_bounds(1.3, 4.1, true), None);
    c.keys = Some(json!({"keyframe_times":[0.,2.,4.,6.]}).into());
    assert_eq!(c.trim_bounds(1.3, 4.1, true), Some((0., 6.)));
    assert!(c.history.is_empty());
    assert_eq!(
        crate::ui::encoder_row(" V....D h264_amf   AMD H.264"),
        Some(("h264_amf", "AMD H.264"))
    );
    assert_eq!(crate::ui::encoder_row(" V..... = Video"), None);
}

#[test]
fn dialog_close_button_and_backdrop_dismiss() {
    let mut e = Editor::new(Context::default());
    e.panel = "Encoders".into();
    e.all_encoders = true;
    e.encoder_rows = Some(vec![("libx264".into(), "H.264 video encoder".into()); 90]);
    for _ in 0..5 {
        frame(&mut e, vec![]);
    }
    let close = e
        .app
        .1
        .read_response(egui::Id::new("dialog close"))
        .unwrap()
        .rect;
    assert!(close.width() >= 34.);
    click(&mut e, close.center().x, close.center().y);
    assert!(e.panel.is_empty());
    e.panel = "Keyboard shortcuts".into();
    for _ in 0..4 {
        frame(&mut e, vec![]);
    }
    click(&mut e, 12., 200.);
    assert!(e.panel.is_empty());
}

#[test]
fn timeline_options_stay_open_and_route_shortcuts() {
    let mut e = Editor::new(Context::default());
    e.clips.push(clip());
    for _ in 0..3 {
        frame(&mut e, vec![]);
    }
    click(&mut e, 532., 595.);
    for _ in 0..5 {
        frame(&mut e, vec![]);
    }
    click(&mut e, 515., 372.);
    assert_eq!(e.zoom, 1.25);
    click(&mut e, 515., 372.);
    assert_eq!(e.zoom, 1.5625);
    click(&mut e, 373., 545.);
    assert_eq!(e.panel, "Keyboard shortcuts");
    for _ in 0..4 {
        frame(&mut e, vec![]);
    }
    frame(
        &mut e,
        vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(e.panel.is_empty());
}

#[test]
fn advanced_mixer_opens_without_changing_the_encoder() {
    let mut e = Editor::new(Context::default());
    e.mode = 1;
    e.prefs.current.advanced_encoder = "hevc_amf".into();
    for _ in 0..3 {
        frame(&mut e, vec![]);
    }
    click(&mut e, 493., 203.);
    assert_eq!(e.panel, "Audio mixer");
    for _ in 0..4 {
        frame(&mut e, vec![]);
    }
    let close = e
        .app
        .1
        .read_response(egui::Id::new("dialog close"))
        .unwrap()
        .rect
        .center();
    click(&mut e, close.x, close.y);
    assert!(e.panel.is_empty());
    assert_eq!(e.prefs.current.advanced_encoder, "hevc_amf");
}

#[test]
fn failed_replacement_restarts_interrupted_lossless_probe() {
    let _media = crate::ffmpeg::media_test_guard();
    let mut e = Editor::new(Context::default());
    e.clips.push(clip());
    e.mode = 2;
    e.loading_keys = true;
    let folder = tempfile::tempdir().unwrap();
    e.load(vec![folder.path().to_owned()], false);
    let interrupted = e.key_request;
    wait(&mut e, |e| !e.importing);
    assert_eq!(e.clips.len(), 1);
    assert!(e.key_request > interrupted);
}

#[test]
#[ignore = "release-mode native rendering benchmark"]
fn native_frame_cost() {
    use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
    let ctx = Context::default();
    let mut e = Editor::new(ctx.clone());
    e.clips.push(clip());
    let mut painter = EguiSoftwareRender::new(ColorFieldOrder::Bgra)
        .with_caching(true)
        .with_allow_raster_opt(true)
        .with_convert_tris_to_rects(true);
    let mut original =
        reference_renderer::EguiSoftwareRender::new(reference_renderer::ColorFieldOrder::Bgra)
            .with_caching(true)
            .with_allow_raster_opt(true)
            .with_convert_tris_to_rects(true);
    let (w, h) = (925, 1390);
    let mut pixels = vec![[0; 4]; w * h];
    let mut reference = pixels.clone();
    let mut buffer = BufferMutRef::new(&mut pixels, w, h);
    let mut old = reference_renderer::BufferMutRef::new(&mut reference, w, h);
    for case in ["pointer", "hover", "click", "video"] {
        let mut samples = [vec![], vec![]];
        for i in 0..220 {
            let mut raw = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    pos2(0., 0.),
                    egui::vec2(578., 869.),
                )),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(2.);
            let pos = match case {
                "hover" => pos2(74. + 107. * (i % 3) as f32, 134.),
                "click" => pos2(492., 203.),
                _ => pos2(30. + (i % 20) as f32, 400.),
            };
            raw.events.push(Event::PointerMoved(pos));
            if case == "click" {
                raw.events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: i % 2 == 0,
                    modifiers: Modifiers::NONE,
                });
            }
            if case == "video" || e.preview.texture.is_none() {
                e.preview.texture = Some(ctx.load_texture(
                    "frame",
                    egui::ColorImage::filled(
                        [540, 304],
                        egui::Color32::from_rgb(i as u8, 120, 150),
                    ),
                    egui::TextureOptions::LINEAR,
                ));
                e.preview.at = i as f64 / 30.;
            }
            let start = Instant::now();
            let out = ctx.run_ui(raw, |ui| e.draw(ui));
            let shapes = ctx.tessellate(out.shapes, out.pixels_per_point);
            let shared = start.elapsed();
            // Replay identical paint jobs, alternating order to balance cache effects.
            for backend in [i % 2, 1 - i % 2] {
                let t = Instant::now();
                if backend == 0 {
                    original.render(&mut old, &shapes, &out.textures_delta, out.pixels_per_point);
                } else {
                    painter.render_to_canvas(
                        w,
                        h,
                        &shapes,
                        &out.textures_delta,
                        out.pixels_per_point,
                    );
                    painter.copy_canvas(&mut buffer);
                }
                let elapsed = shared + t.elapsed();
                if i >= 20 {
                    samples[backend].push(elapsed);
                }
            }
        }
        for (name, mut data) in ["original", "optimized"].into_iter().zip(samples) {
            data.sort();
            println!("{case} {name} median {:?} p95 {:?}", data[99], data[189]);
        }
    }
}

#[test]
fn optimized_window_matches_reference_renderer() {
    use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
    use reference_renderer as original;
    let ctx = Context::default();
    let mut e = Editor::new(ctx.clone());
    e.clips.push(clip());
    let mut current = EguiSoftwareRender::new(ColorFieldOrder::Bgra)
        .with_caching(true)
        .with_allow_raster_opt(true)
        .with_convert_tris_to_rects(true);
    let mut baseline = original::EguiSoftwareRender::new(original::ColorFieldOrder::Bgra)
        .with_caching(true)
        .with_allow_raster_opt(true)
        .with_convert_tris_to_rects(true);
    for dpi in [1., 1.25, 1.5, 2.] {
        let scale = dpi * 0.8_f32;
        let w = (578. * scale).round() as usize;
        let h = (869. * scale).round() as usize;
        let mut expected = vec![[0; 4]; w * h];
        let mut actual = expected.clone();
        for (i, size) in [
            [540, 304],
            [513, 287],
            [180, 102],
            [121, 304],
            [320, 180],
            [257, 145],
            [321, 181],
        ]
        .into_iter()
        .enumerate()
        {
            let mut raw = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    pos2(0., 0.),
                    egui::vec2(w as f32 / scale, h as f32 / scale),
                )),
                events: vec![Event::PointerMoved(pos2(74. + 107. * i as f32, 134.))],
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpi);
            let pixels = (0..size[0] * size[1])
                .map(|n| {
                    // Cover transparency at a block boundary and in a partial tail.
                    let a = match i {
                        4 => n as u8,
                        5 if n == 256 => 127,
                        6 if n == size[0] * size[1] - 1 => 254,
                        _ => 255,
                    };
                    egui::Color32::from_rgba_unmultiplied(
                        (n * 17) as u8,
                        (n * 37) as u8,
                        (n * 119) as u8,
                        a,
                    )
                })
                .collect();
            e.preview.texture = Some(ctx.load_texture(
                "test frame",
                egui::ColorImage::new(size, pixels),
                egui::TextureOptions::LINEAR,
            ));
            e.prefs.current.crop = i % 2;
            e.preview.at = i as f64;
            let out = ctx.run_ui(raw, |ui| e.draw(ui));
            let shapes = ctx.tessellate(out.shapes, out.pixels_per_point);
            baseline.render(
                &mut original::BufferMutRef::new(&mut expected, w, h),
                &shapes,
                &out.textures_delta,
                out.pixels_per_point,
            );
            current.render_to_canvas(w, h, &shapes, &out.textures_delta, out.pixels_per_point);
            current.copy_canvas(&mut BufferMutRef::new(&mut actual, w, h));
            if let Some(n) = expected.iter().zip(&actual).position(|(a, b)| a != b) {
                panic!(
                    "dpi {dpi}, frame {i}, pixel ({},{}): {:?} != {:?}",
                    n % w,
                    n / w,
                    actual[n],
                    expected[n]
                );
            }
        }
    }
}

#[test]
fn rounded_preview_does_not_read_past_last_row() {
    use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
    let ctx = Context::default();
    let mut e = Editor::new(ctx.clone());
    e.clips.push(clip());
    e.preview.texture = Some(ctx.load_texture(
        "odd size",
        egui::ColorImage::filled([539, 303], egui::Color32::RED),
        egui::TextureOptions::LINEAR,
    ));
    let mut renderer = EguiSoftwareRender::new(ColorFieldOrder::Rgba)
        .with_caching(true)
        .with_allow_raster_opt(true)
        .with_convert_tris_to_rects(true);
    let mut pixels = vec![[0; 4]; 578 * 869];
    for _ in 0..3 {
        let mut raw = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                pos2(0., 0.),
                egui::vec2(578., 869.),
            )),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.25);
        let out = ctx.run_ui(raw, |ui| e.draw(ui));
        let shapes = ctx.tessellate(out.shapes, out.pixels_per_point);
        renderer.render(
            &mut BufferMutRef::new(&mut pixels, 578, 869),
            &shapes,
            &out.textures_delta,
            out.pixels_per_point,
        );
    }
    assert_eq!(pixels[380 * 578 + 280], [255, 0, 0, 255]);
}

#[test]
#[ignore = "Requires VIDCORD_PAUSE_FIXTURE, a 20+ second video with audio"]
fn repeated_resume_latency() {
    let _media = crate::ffmpeg::media_test_guard();
    let path = std::env::var_os("VIDCORD_PAUSE_FIXTURE").unwrap();
    let mut e = Editor::new(Context::default());
    e.preview.sound = true; // Test builds silence the device after mixing.
    e.load(vec![path.into()], false);
    wait(&mut e, |e| e.ready() && e.preview.texture.is_some());
    e.seek(16.6, true);
    wait(&mut e, |e| e.preview.at > 16.7);
    let mut times = vec![];
    for _ in 0..10 {
        e.toggle();
        let at = e.preview.at;
        std::thread::sleep(Duration::from_millis(120));
        e.tick();
        assert_eq!(at, e.preview.at);
        let start = Instant::now();
        e.toggle();
        while e.preview.at <= at {
            assert!(e.preview.playing && start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
            e.tick();
        }
        times.push(start.elapsed().as_millis());
        wait(&mut e, |e| e.preview.at >= at + 0.1);
    }
    eprintln!("resume to next frame (ms): {times:?}");
}

#[test]
fn advanced_clock_drag_commits_both_handles_and_undo() {
    let mut e = Editor::new(Context::default());
    e.clips.push(clip());
    e.mode = 1;
    e.clock_labels = true;
    frame(&mut e, vec![]);
    for (start, end) in [(142., 215.5), (436., 362.5)] {
        let from = pos2(start, 638.);
        let to = pos2(end, 638.);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut e, vec![Event::PointerMoved(from)]);
        frame(&mut e, vec![button(from, true)]);
        frame(&mut e, vec![Event::PointerMoved(to)]);
        frame(&mut e, vec![button(to, false)]);
    }
    assert_eq!((e.clips[0].start, e.clips[0].end), (6., 18.));
    assert_eq!(e.clips[0].history.len(), 2);
    click(&mut e, 412., 595.);
    assert_eq!((e.clips[0].start, e.clips[0].end), (6., 24.));
}

#[test]
fn automatic_and_pinned_encoder_choices_are_distinct() {
    let ctx = Context::default();
    let mut e = Editor::new(ctx.clone());
    ctx.enable_accesskit();
    e.encoders = vec![("libx264".into(), "CPU".into())];
    e.auto = "libx264".into();
    for (name, expected) in [
        ("", "Automatic"),
        ("libx264", "CPU"),
        ("h264_nvenc", "h264_nvenc (unavailable)"),
    ] {
        e.prefs.current.encoder = name.into();
        let output = ctx.run_ui(RawInput::default(), |ui| e.draw(ui));
        let update = output.platform_output.accesskit_update.unwrap();
        let node = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Encoder"))
            .unwrap();
        assert_eq!(node.1.value(), Some(expected));
    }
}

#[test]
fn trim_handle_commits_when_move_and_release_share_a_frame() {
    let mut e = Editor::new(Context::default());
    e.clips.push(clip());
    e.mode = 1;
    frame(&mut e, vec![]);
    let from = pos2(122., 638.);
    let to = pos2(205.5, 638.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(&mut e, vec![Event::PointerMoved(from), button(from, true)]);
    frame(&mut e, vec![Event::PointerMoved(to), button(to, false)]);
    assert_eq!(e.clips[0].start, 6.);
    assert!(e.drag_origin.is_none());
    let end = pos2(456., 638.);
    let new_end = pos2(372.5, 638.);
    frame(
        &mut e,
        vec![
            Event::PointerMoved(end),
            button(end, true),
            Event::PointerMoved(new_end),
            button(new_end, false),
        ],
    );
    assert_eq!(e.clips[0].end, 18.);
    assert_eq!(e.clips[0].history.len(), 2);
    let outside = pos2(200., 450.);
    frame(
        &mut e,
        vec![
            Event::PointerMoved(outside),
            button(outside, true),
            Event::PointerMoved(to),
            button(to, false),
        ],
    );
    assert_eq!(e.clips[0].history.len(), 2);
}

#[test]
fn advanced_encoder_autocomplete() {
    let mut e = Editor::new(Context::default());
    e.mode = 1;
    e.encoders = vec![
        ("libx264".into(), "CPU".into()),
        ("h264_nvenc".into(), "NVIDIA".into()),
        ("hevc_nvenc".into(), "NVIDIA".into()),
    ];
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    frame(&mut e, vec![]);
    click(&mut e, 410., 204.);
    assert!(egui::Popup::is_any_open(&e.app.1));
    frame(&mut e, vec![Event::Text("NV".into())]);
    assert_eq!(e.prefs.current.advanced_encoder, "NV");
    frame(&mut e, vec![key(egui::Key::ArrowDown)]);
    frame(&mut e, vec![key(egui::Key::Enter)]);
    assert_eq!(e.prefs.current.advanced_encoder, "hevc_nvenc");
    assert!(!egui::Popup::is_any_open(&e.app.1));
    click(&mut e, 410., 204.);
    frame(&mut e, vec![Event::Text("custom_encoder".into())]);
    assert_eq!(e.prefs.current.advanced_encoder, "custom_encoder");
    assert!(!egui::Popup::is_any_open(&e.app.1));
    e.encoder_rows = Some(vec![("libsvtav1".into(), "AV1".into())]);
    click(&mut e, 410., 204.);
    frame(&mut e, vec![]);
    click(&mut e, 410., 276.);
    assert_eq!(e.prefs.current.advanced_encoder, "h264_nvenc");
    click(&mut e, 410., 204.);
    frame(&mut e, vec![Event::Text("svt".into())]);
    frame(&mut e, vec![key(egui::Key::Enter)]);
    assert_eq!(e.prefs.current.advanced_encoder, "libsvtav1");
}

#[test]
fn advanced_encoder_inline_prediction() {
    for key in [egui::Key::Tab, egui::Key::ArrowRight] {
        let mut e = Editor::new(Context::default());
        e.mode = 1;
        e.encoders = vec![("h264_nvenc".into(), "NVIDIA".into())];
        frame(&mut e, vec![]);
        click(&mut e, 410., 204.);
        frame(&mut e, vec![Event::Text("H26".into())]);
        frame(
            &mut e,
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(e.prefs.current.advanced_encoder, "h264_nvenc", "{key:?}");
        assert!(!egui::Popup::is_any_open(&e.app.1));
    }
}

#[test]
fn automatic_tracks_follow_79_per_stream_scores() {
    for (second, expected) in [(59.5, 0), (60., 1)] {
        let c = Clip::new(
            "clip.mp4".into(),
            json!({"duration":100., "audio_tracks":[
                {"bitrate_kbps":100,"duration":100}, {"bitrate_kbps":200,"duration":second}
            ]})
            .into(),
        );
        assert!(c.automatic_audio);
        for mode in [0, 1, 4] {
            assert_eq!(
                c.options(&Profile::default(), mode, "libx264", "out.mp4".into())
                    .unwrap()
                    .audio_track_indices,
                Some(vec![expected])
            );
        }
        assert_eq!(c.preview_track(1), Some(expected));
    }
    let c = Clip::new(
        "clip.mp4".into(),
        json!({"audio_tracks":[{"channels":2},{"channels":6}]}).into(),
    );
    assert_eq!(c.tracks, vec![1]);
}

#[test]
fn live_batch_counts_follow_retries() {
    let mut clips = vec![clip(); 4];
    for (c, phase) in clips
        .iter_mut()
        .zip(["completed", "failed", "cancelled", "encoding"])
    {
        c.set_result(phase, "");
    }
    assert_eq!(
        crate::ui::batch_counts(&clips),
        "1 complete · 1 failed · 1 cancelled"
    );
    media::select_batch(&mut clips, media::BatchSelection::RetryAll);
    assert_eq!(
        crate::ui::batch_counts(&clips),
        "1 complete · 0 failed · 0 cancelled"
    );
}

#[test]
fn stacked_notices_expire_and_dismiss_independently() {
    let mut e = Editor::new(Context::default());
    for i in 0..6 {
        e.message(format!("Message {i}"));
    }
    assert_eq!(e.notices.len(), 5);
    assert_eq!(e.notices[0].0, "Message 1");
    for _ in 0..4 {
        frame(&mut e, vec![]);
    }
    click(&mut e, 539., 39.);
    assert_eq!(e.notices.len(), 4);
    assert_eq!(e.notices.last().unwrap().0, "Message 4");
    e.notices[0].1 -= Duration::from_secs(4);
    frame(&mut e, vec![]);
    assert_eq!(e.notices.len(), 4);
    e.notices[0].1 -= Duration::from_secs(1);
    frame(&mut e, vec![]);
    assert_eq!(e.notices.len(), 3);
}

#[test]
fn mixer_select_all_deselect_and_return_to_automatic() {
    let ctx = Context::default();
    let mut e = Editor::new(ctx.clone());
    ctx.enable_accesskit();
    e.mode = 1;
    e.clips.push(clip());
    e.panel = "Audio mixer".into();
    for (label, expected) in [
        ("Select all tracks", vec![0, 1]),
        ("Deselect all tracks", vec![]),
        ("Automatic", vec![0]),
    ] {
        for _ in 0..3 {
            frame(&mut e, vec![]);
        }
        let output = ctx.run_ui(
            RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    pos2(0., 0.),
                    egui::vec2(578., 869.),
                )),
                ..Default::default()
            },
            |ui| e.draw(ui),
        );
        let tree = output.platform_output.accesskit_update.unwrap();
        let bounds = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .unwrap_or_else(|| panic!("Missing {label}"))
            .1
            .bounds()
            .unwrap();
        click(
            &mut e,
            ((bounds.x0 + bounds.x1) / 2.) as f32,
            ((bounds.y0 + bounds.y1) / 2.) as f32,
        );
        let c = &e.clips[0];
        assert_eq!(c.tracks, expected, "{label}");
        assert_eq!(c.automatic_audio, label == "Automatic");
        assert_eq!(c.preview_track(1), expected.first().copied());
        let opts = c
            .options(&e.prefs.current, 1, "libx264", "out.mp4".into())
            .unwrap();
        assert_eq!(opts.remove_audio, expected.is_empty());
        assert!(!e.prefs.current.mute);
    }
}

fn trim_key(key: egui::Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn trim_range_drag_keeps_length_and_one_history_entry() {
    let mut e = Editor::new(Context::default());
    e.clips.push(clip());
    e.mode = 1;
    e.clips[0].trim(6., 18., false);
    frame(&mut e, vec![]);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let from = pos2(289., 638.);
    let to = pos2(372.5, 638.);
    frame(&mut e, vec![Event::PointerMoved(from), button(from, true)]);
    frame(&mut e, vec![Event::PointerMoved(pos2(310., 638.))]);
    frame(&mut e, vec![Event::PointerMoved(to), button(to, false)]);
    assert_eq!((e.clips[0].start, e.clips[0].end), (12., 24.));
    assert_eq!(e.clips[0].history.len(), 2);
    click(&mut e, 412., 595.);
    assert_eq!((e.clips[0].start, e.clips[0].end), (6., 18.));
}

#[test]
fn trim_time_commit_previews_and_rejected_input_survives_blur() {
    let mut e = Editor::new(Context::default());
    e.clips.push(clip());
    e.mode = 1;
    frame(&mut e, vec![]);
    for (x, text, time) in [(64., "3", 3.), (504., "0:15", 15.), (504., "0:72", 15.)] {
        click(&mut e, x, 638.);
        frame(&mut e, vec![]);
        frame(&mut e, vec![Event::Text(text.into())]);
        frame(&mut e, vec![trim_key(egui::Key::Enter, Modifiers::NONE)]);
        frame(&mut e, vec![]);
        assert_eq!(e.active_end, x > 300.);
        assert_eq!(e.preview.at, time);
    }
    assert_eq!(e.invalid_times[1], Some((15., "0:72".into())));
    assert_eq!(e.clips[0].history.len(), 2);
    frame(
        &mut e,
        vec![trim_key(egui::Key::ArrowLeft, Modifiers::SHIFT)],
    );
    assert_eq!((e.clips[0].start, e.clips[0].end), (3., 14.98));
    frame(&mut e, vec![]);
    assert!(e.invalid_times[1].is_none());
}

#[test]
fn trim_handles_have_independent_keyboard_focus() {
    let mut e = Editor::new(Context::default());
    e.clips.push(clip());
    frame(&mut e, vec![]);
    for (end, key) in [(false, egui::Key::ArrowRight), (true, egui::Key::ArrowLeft)] {
        e.app
            .1
            .memory_mut(|m| m.request_focus(egui::Id::new(("trim", end))));
        frame(&mut e, vec![]);
        frame(&mut e, vec![trim_key(key, Modifiers::NONE)]);
        assert_eq!(e.active_end, end);
    }
    assert_eq!((e.clips[0].start, e.clips[0].end), (0.02, 23.98));
}

#[test]
fn batch_exit_restores_single_mode_on_clear_or_remove() {
    for mode in 1..=3 {
        for clear in [true, false] {
            let mut e = Editor::new(Context::default());
            e.change_mode(mode);
            e.clips.extend([clip(), clip()]);
            e.change_mode(4);
            frame(&mut e, vec![]);
            if clear {
                click(&mut e, 500., 317.);
            } else {
                click(&mut e, 507., 362.);
            }
            assert_eq!(e.clips.len(), usize::from(!clear));
            assert_eq!(e.mode, mode);
        }
    }
}

#[test]
fn trim_lossless_nudges_move_inward_to_neighboring_keyframes() {
    let mut e = Editor::new(Context::default());
    let mut c = clip();
    c.keys = Some(json!({"keyframe_times":[0.,2.,5.,12.,22.]}).into());
    e.clips.push(c);
    e.mode = 2;
    frame(&mut e, vec![]);
    frame(
        &mut e,
        vec![trim_key(egui::Key::ArrowRight, Modifiers::SHIFT)],
    );
    e.active_end = true;
    frame(
        &mut e,
        vec![trim_key(egui::Key::ArrowLeft, Modifiers::SHIFT)],
    );
    assert_eq!((e.clips[0].start, e.clips[0].end), (2., 22.));
}
