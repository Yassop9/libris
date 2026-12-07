//! macOS treats a click on an app that is still running as "show yourself" rather than a new
//! launch. Libris has no window, so without this the click did nothing once its page was
//! closed. Here the app joins the normal AppKit loop and reopens the page on that click.

use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate};
use objc2_foundation::NSObjectProtocol;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LibrisAppDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            crate::server::open_browser();
            false
        }
    }
);

/// Runs `server` on another thread and the AppKit loop on this one (the main thread), until
/// the app is quit from the Dock or the server exits the process.
pub fn run(server: impl FnOnce() + Send + 'static) -> ! {
    let Some(main_thread) = MainThreadMarker::new() else {
        server();
        std::process::exit(0);
    };
    let app = NSApplication::sharedApplication(main_thread);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(main_thread), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    std::thread::spawn(server);
    app.run();
    crate::app::quit()
}
