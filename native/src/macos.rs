//! macOS Finder sends an Open Documents Apple event, including on cold starts.
use crate::events::{AppHandle, Event};
use objc2::{
    define_class, msg_send, rc::Retained, sel, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSObject, NSString};
use std::{cell::RefCell, path::PathBuf};

thread_local! {
    static TARGET:RefCell<(Option<AppHandle>, Vec<PathBuf>)>=const {RefCell::new((None,Vec::new()))};
}
define_class!(
    // SAFETY: NSObject has no additional subclass invariants.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    pub struct Documents;
    impl Documents {
        // SAFETY: the event manager calls the two-descriptor selector on the UI thread.
        #[unsafe(method(openDocuments:withReplyEvent:))]
        fn open(&self,event:&NSAppleEventDescriptor,_reply:Option<&NSAppleEventDescriptor>){
            let Some(list)=event.paramDescriptorForKeyword(u32::from_be_bytes(*b"----")) else{return};
            let paths=(1..=list.numberOfItems()).filter_map(|i|{
                let url=list.descriptorAtIndex(i)?.fileURLValue()?;
                Some(PathBuf::from(url.path()?.to_string()))
            }).collect::<Vec<_>>();
            TARGET.with(|target|{
                let mut target=target.borrow_mut();
                if let Some(app)=&target.0{app.send(Event::Open(paths))}
                else {target.1.extend(paths)}
            });
        }
    }
);
pub fn listen() -> Retained<Documents> {
    let main = MainThreadMarker::new().expect("macOS UI must run on main thread");
    let this = Documents::alloc(main).set_ivars(());
    // SAFETY: initialized NSObject, with the exact selector declared above.
    unsafe {
        let handler: Retained<Documents> = msg_send![super(this), init];
        NSAppleEventManager::sharedAppleEventManager()
            .setEventHandler_andSelector_forEventClass_andEventID(
                &handler,
                sel!(openDocuments:withReplyEvent:),
                u32::from_be_bytes(*b"aevt"),
                u32::from_be_bytes(*b"odoc"),
            );
        handler
    }
}
pub fn attach(app: AppHandle) {
    TARGET.with(|target| {
        let mut target = target.borrow_mut();
        if !target.1.is_empty() {
            app.send(Event::Open(std::mem::take(&mut target.1)))
        }
        target.0 = Some(app);
    });
}
pub fn progress(percent: Option<u64>) {
    if let Some(main) = MainThreadMarker::new() {
        let label = percent.map(|p| NSString::from_str(&format!("{}%", p.min(100))));
        NSApplication::sharedApplication(main)
            .dockTile()
            .setBadgeLabel(label.as_deref());
    }
}
