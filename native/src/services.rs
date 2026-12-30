use crate::{
    app::{Editor, Preferences},
    encoders,
    events::Event,
    feedback,
    media::{Profile, CROPS, RES},
    updates,
};
use serde_json::Value;

impl Preferences {
    /// Read the installed editor's settings once. Keep native writes separate
    /// so evaluation builds cannot overwrite the production encoder cache.
    pub fn migrate(data: &Value) -> Self {
        // 7.9 stored one capabilities table shared by autosave and every preset.
        let encoders = data["encoder_capabilities"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let current = profile(data, Profile::default(), encoders);
        let mut presets = std::collections::BTreeMap::new();
        for entry in data["presets"].as_array().into_iter().flatten() {
            if let (Some(name), Some(settings)) = (entry["name"].as_str(), entry.get("settings")) {
                if !name.trim().is_empty() && settings.is_object() {
                    presets.insert(name.into(), profile(settings, current.clone(), encoders));
                }
            }
        }
        Self {
            current,
            presets,
            manual_directory: data["ffmpeg_manual_directory"]
                .as_str()
                .filter(|v| !v.trim().is_empty())
                .map(Into::into),
            update_last_check: data["update_last_check"].as_f64().unwrap_or_default() as u64,
            update_dismissed_version: data["update_dismissed_version"].as_str().map(str::to_owned),
        }
    }
}
fn profile(v: &Value, mut p: Profile, encoders: &[Value]) -> Profile {
    let string = |key: &str| v[key].as_str().unwrap_or_default();
    let choice = |key: &str, list: &[&str]| {
        list.iter()
            .position(|s| s.eq_ignore_ascii_case(string(key)))
            .unwrap_or_default()
    };
    let flag = |key: &str| v[key].as_bool().unwrap_or(false);
    p.mode = if flag("gif_mode") {
        3
    } else if flag("lossless_mode") || (v["lossless_mode"].is_null() && v["quality_index"] == 5) {
        2
    } else if flag("advanced_mode") {
        1
    } else {
        0
    };
    p.target = match v["quality_index"].as_u64() {
        Some(i @ 2..=5) => i as usize - 1,
        _ => 0,
    };
    p.batch_start = v["batch_trim_start_seconds"]
        .as_f64()
        .unwrap_or_default()
        .max(0.);
    p.batch_end = v["batch_trim_end_seconds"]
        .as_f64()
        .unwrap_or_default()
        .max(0.);
    p.size = string("advanced_target_size").into();
    p.resolution = choice("advanced_resolution", &RES);
    p.crop = choice("crop_aspect_ratio", &CROPS);
    p.fps = choice("fps_option", &["off", "24", "30", "60"]);
    p.advanced_fps = string("advanced_fps").into();
    p.advanced_encoder = match string("advanced_encoder") {
        "" => "libx264",
        name => name,
    }
    .into();
    let label = string("encoder_label");
    p.encoder = if label.is_empty() {
        String::new()
    } else {
        let index = v["encoder_index"].as_u64().unwrap_or_default() as usize;
        encoders
            .iter()
            .find(|item| item["label"] == label)
            .or_else(|| encoders.get(index.min(encoders.len().saturating_sub(1))))
            .and_then(|item| item["name"].as_str())
            .unwrap_or_default()
            .into()
    };
    p.mute = flag("remove_audio");
    p.merge = flag("audio_merge_tracks");
    p.normalize = flag("audio_normalize");
    p.gif_size = match v["gif_target_mb"].as_u64() {
        Some(10) => 1,
        Some(20) => 2,
        _ => 0,
    };
    p.gif_fps = match v["gif_fps"].as_u64() {
        Some(30) => 1,
        Some(50) => 2,
        _ => 0,
    };
    p.format = choice("gif_output_format", &["gif", "webp"]);
    if v["output_destination"].is_string() {
        p.destination = choice(
            "output_destination",
            &["downloads", "source", "ask", "custom"],
        );
        p.folder = string("custom_output_directory").into();
    }
    if v["completion_action"].is_string() {
        p.action = choice("completion_action", &["copy", "reveal", "none"])
    }
    if v["close_app_after_export"].is_boolean() {
        p.close = flag("close_app_after_export")
    }
    p
}
impl Editor {
    pub fn install_tools(&mut self, privileged: bool) {
        let app = self.app.clone();
        self.installing = true;
        self.runtime.spawn(async move {
            let result =
                encoders::install_ffmpeg_dependency(Some(encoders::FfmpegInstallOptions {
                    allow_privileged: Some(privileged),
                }))
                .await;
            app.send(Event::Installed(result));
        });
    }
    pub fn feedback(&mut self) {
        self.sending = true;
        let description = (!self.description.trim().is_empty()).then(|| self.description.clone());
        let app = self.app.clone();
        self.runtime.spawn(async move {
            let mut failed = None;
            let send = async {
                let report = feedback::collect_bug_report(description).await?;
                let result = feedback::send_bug_report(
                    report.subject.clone(),
                    report.body.clone(),
                    env!("VIDCORD_FEEDBACK_HEADER").into(),
                )
                .await;
                if result.is_err() {
                    failed = Some(report);
                } else if !report.report_path.is_empty() {
                    let _ = feedback::delete_bug_report(report.report_path).await;
                }
                result
            };
            app.send(Event::Sent(send.await, failed))
        });
    }
    pub fn check_updates(&mut self) {
        self.panel = "Updates".into();
        self.query_release();
    }
    pub fn query_release(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.release_version = None;
        self.update = None;
        self.update_message = "Checking for updates…".into();
        let app = self.app.clone();
        self.runtime.spawn(async move {
            app.send(Event::Update(
                updates::check_for_updates(env!("CARGO_PKG_VERSION").into()).await,
            ))
        });
    }
    pub fn install_release(&mut self) {
        let Some(tag) = self.update.take() else {
            return;
        };
        let app = self.app.clone();
        self.update_message = "Downloading and verifying installer…".into();
        self.runtime.spawn(async move {
            let result = updates::download_and_open_update_installer(tag).await;
            app.send(Event::Message(result.map_or_else(
                |e| e,
                |v| {
                    let name = v["installer_name"].as_str().unwrap_or_default();
                    if name.ends_with(".AppImage") {
                        "Verified AppImage ready. Quit vidcord and replace your previous AppImage."
                            .into()
                    } else if cfg!(target_os = "linux") {
                        format!("Install {name} with your package manager to upgrade vidcord.")
                    } else if cfg!(target_os = "macos") {
                        "Quit vidcord and replace the app in Applications.".into()
                    } else {
                        "Quit vidcord, then click Install in the verified installer.".into()
                    }
                },
            )))
        });
        self.panel.clear();
    }
}
