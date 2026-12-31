use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{mpsc::Sender, Arc},
};

pub enum ClipboardInput {
    Files(Vec<PathBuf>),
    Video(tempfile::NamedTempFile),
}

pub enum Snapshot {
    Copied(arboard::Clipboard),
    Saved {
        path: PathBuf,
        action: usize,
        close: bool,
    },
}

pub enum Event {
    Open(Vec<PathBuf>),
    Pasted(u64, Result<ClipboardInput, String>),
    ToolsChecked(Result<Option<PathBuf>, String>),
    Installed(crate::encoders::FfmpegInstallResult),
    Sent(Result<(), String>, Option<crate::feedback::BugReport>),
    CheckRelease,
    Update(Result<Value, String>),
    Scan(u64, String),
    Snapshot(u64, Result<Snapshot, String>),
    Encoders(Vec<(String, String)>, String, bool, Option<bool>),
    Imported(
        u64,
        Vec<(PathBuf, Arc<Value>)>,
        String,
        Option<crate::preview::OpeningFrame>,
    ),
    Keys(u64, Result<Arc<Value>, String>),
    Progress(Value),
    BatchDone(Vec<crate::compression::BatchItemResult>),
    SavedRow(usize),
    Sizes(u64, u64),
    Published(Result<Vec<PathBuf>, String>),
    Finished(Result<Vec<PathBuf>, String>),
    Message(String),
    Info(u64, Vec<(String, String)>),
}
#[derive(Clone)]
pub struct AppHandle(pub Sender<Event>, pub egui::Context);
impl AppHandle {
    pub fn send(&self, event: Event) {
        if self.0.send(event).is_ok() {
            self.1.request_repaint()
        }
    }
    pub fn emit(
        &self,
        name: &str,
        payload: impl serde::Serialize,
    ) -> Result<(), serde_json::Error> {
        if name == "compress-done" {
            let result = serde_json::to_value(payload)?;
            if let (Some(input), Some(output)) = (
                result["input_size_bytes"].as_u64(),
                result["output_size_bytes"].as_u64(),
            ) {
                self.send(Event::Sizes(input, output))
            }
        } else if name.ends_with("-progress") {
            self.send(Event::Progress(serde_json::to_value(payload)?))
        }
        Ok(())
    }
}
