use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{mpsc::Sender, Arc},
};

pub enum Event {
    Open(Vec<PathBuf>),
    Pasted(u64, Result<tempfile::NamedTempFile, String>),
    ToolsChecked(Result<Option<PathBuf>, String>),
    Installed(crate::encoders::FfmpegInstallResult),
    Sent(Result<(), String>),
    CheckRelease,
    Update(Result<Value, String>),
    Scan(u64, String),
    Snapshot(Result<Option<arboard::Clipboard>, String>),
    Encoders(Vec<(String, String)>, String, bool),
    Imported(u64, Vec<(PathBuf, Arc<Value>)>, String),
    Keys(u64, Result<Arc<Value>, String>),
    Progress(Value),
    BatchDone(Value),
    SavedRow(usize),
    Sizes(u64, u64),
    Published(Result<Vec<PathBuf>, String>),
    Finished(Result<Vec<PathBuf>, String>),
    Message(String),
    Info(String),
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
        if name == "batch-done" {
            self.send(Event::BatchDone(serde_json::to_value(payload)?))
        } else if name == "compress-done" {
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
