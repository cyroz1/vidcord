//! Compatibility boundary between egui-winit and the zbus 6 AT-SPI adapter.
//! Only translate trees while an assistive client is active. AccessKit keeps
//! the serialized schema across the Tree -> TreeInfo Rust API rename.
pub fn translate(update: accesskit::TreeUpdate) -> serde_json::Result<current::TreeUpdate> {
    serde_json::from_slice(&serde_json::to_vec(&update)?)
}

#[cfg(target_os = "linux")]
pub use linux::Adapter;

#[cfg(target_os = "linux")]
mod linux {
    struct Handler<T>(T);
    impl<T: accesskit::ActivationHandler> current::ActivationHandler for Handler<T> {
        fn request_initial_tree(&mut self) -> Option<current::TreeUpdate> {
            self.0
                .request_initial_tree()
                .and_then(|tree| super::translate(tree).ok())
        }
    }
    impl<T: accesskit::ActionHandler> current::ActionHandler for Handler<T> {
        fn do_action(&mut self, action: current::ActionRequest) {
            if let Ok(action) =
                serde_json::to_vec(&action).and_then(|bytes| serde_json::from_slice(&bytes))
            {
                self.0.do_action(action);
            }
        }
    }
    impl<T: accesskit::DeactivationHandler> current::DeactivationHandler for Handler<T> {
        fn deactivate_accessibility(&mut self) {
            self.0.deactivate_accessibility();
        }
    }
    pub struct Adapter(nexaccess_unix::Adapter);
    impl Adapter {
        pub fn new(
            activate: impl accesskit::ActivationHandler + Send + 'static,
            action: impl accesskit::ActionHandler + Send + 'static,
            deactivate: impl accesskit::DeactivationHandler + Send + 'static,
        ) -> Self {
            Self(nexaccess_unix::Adapter::new(
                Handler(activate),
                Handler(action),
                Handler(deactivate),
            ))
        }
        pub fn set_root_window_bounds(&mut self, outer: accesskit::Rect, inner: accesskit::Rect) {
            let rect = |r: accesskit::Rect| current::Rect::new(r.x0, r.y0, r.x1, r.y1);
            self.0.set_root_window_bounds(rect(outer), rect(inner))
        }
        pub fn update_window_focus_state(&mut self, focused: bool) {
            self.0.update_window_focus_state(focused)
        }
        pub fn update_if_active(&mut self, update: impl FnOnce() -> accesskit::TreeUpdate) {
            self.0.update_if_active(|| {
                let tree = update();
                let focus = current::NodeId(tree.focus.0);
                super::translate(tree).unwrap_or_else(|_| current::TreeUpdate {
                    nodes: vec![(focus, current::Node::new(current::Role::Window))],
                    tree: Some(current::TreeInfo::new(focus)),
                    tree_id: current::TreeId::ROOT,
                    focus,
                })
            })
        }
    }
}
