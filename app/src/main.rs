//! A button on the right edge of the Delta window. It shows or hides the dashboard beside Delta, for every thread.
//! With Accessibility permission it narrows the Delta window to make room; without it, the panel covers part of Delta.
//! Drag the button, or the panel's left edge, to change the width.
//! The number on it counts the work that needs you; a new PR event also sends a macOS notification.
//! Toggle: click the button, press Ctrl+Option+D, or send SIGUSR1. Quit: right-click the button.
//! Usage: dev-dashboard-app DELTA_BUNDLE_ID [DASHBOARD_URL]
mod news;
mod system;

use block2::{DynBlock, RcBlock};
use news::{news, Seen};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_user_notifications::*;
use objc2_web_kit::*;
use serde_json::Value;
use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::sync::mpsc::{channel, Receiver};
use std::sync::LazyLock;
use std::time::Duration;

const MIN_WIDTH: f64 = 320.0;
const MIN_DELTA: f64 = 480.0;
static DELTA_ID: LazyLock<String> = LazyLock::new(|| std::env::args().nth(1).expect("usage: dev-dashboard-app DELTA_BUNDLE_ID [URL]"));
/// The second argument is another feed, for tests.
static PAGE: LazyLock<String> = LazyLock::new(|| std::env::args().nth(2).unwrap_or("http://127.0.0.1:8765/".into()));

thread_local! { static APP: OnceCell<Retained<App>> = const { OnceCell::new() }; }
fn app() -> Retained<App> {
    APP.with(|a| a.get().expect("the app did not start").clone())
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}
fn right(r: NSRect) -> f64 {
    r.origin.x + r.size.width
}
fn s(t: &str) -> Retained<NSString> {
    NSString::from_str(t)
}
fn open_url(u: &str) {
    if let Some(u) = NSURL::URLWithString(&s(u)) {
        NSWorkspace::sharedWorkspace().openURL(&u);
    }
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    struct Panel;
    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool { true }
    }
);
impl Panel {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        let mask = NSWindowStyleMask::NonactivatingPanel | NSWindowStyleMask::Borderless;
        let p: Retained<Self> = unsafe {
            msg_send![super(this), initWithContentRect: NSRect::ZERO, styleMask: mask, backing: NSBackingStoreType::Buffered, defer: false]
        };
        p.setLevel(NSFloatingWindowLevel);
        p.setHidesOnDeactivate(false);
        unsafe { p.setReleasedWhenClosed(false) };
        p.setCollectionBehavior(NSWindowCollectionBehavior::MoveToActiveSpace | NSWindowCollectionBehavior::FullScreenAuxiliary);
        p
    }
}

/// A click toggles the panel; a sideways drag sets its width.
fn track_drag(v: &NSView, click: bool) {
    let start = NSEvent::mouseLocation().x;
    let (app, mut moved) = (app(), false);
    let Some(win) = v.window() else { return };
    while let Some(e) = win.nextEventMatchingMask(NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp) {
        let x = NSEvent::mouseLocation().x;
        if e.r#type() == NSEventType::LeftMouseUp {
            break;
        }
        if !moved && (x - start).abs() < 4.0 {
            continue;
        }
        if !moved {
            moved = true;
            app.drag_began(x);
        }
        app.drag(x);
    }
    if moved {
        app.ivars().dragging.set(false);
        app.follow();
    } else if click {
        app.toggle();
    }
}
define_class!(
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    struct TabButton;
    impl TabButton {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _e: &NSEvent) { track_drag(self, true) }
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _e: Option<&NSEvent>) -> bool { true }
    }
);
define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct Edge;
    impl Edge {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _e: &NSEvent) { track_drag(self, false) }
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _e: Option<&NSEvent>) -> bool { true }
        #[unsafe(method(resetCursorRects))]
        fn cursor(&self) {
            #[allow(deprecated)]
            self.addCursorRect_cursor(self.bounds(), &NSCursor::resizeLeftRightCursor());
        }
        #[unsafe(method(drawRect:))]
        fn draw(&self, _r: NSRect) {
            let b = self.bounds();
            NSColor::windowBackgroundColor().setFill();
            NSBezierPath::fillRect(b);
            NSColor::tertiaryLabelColor().setFill();
            let grip = rect(b.size.width / 2.0 - 1.5, b.size.height / 2.0 - 20.0, 3.0, 40.0);
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(grip, 1.5, 1.5).fill();
        }
    }
);

struct Ivars {
    tab: Retained<Panel>,
    board: Retained<Panel>,
    button: Retained<TabButton>,
    web: OnceCell<Retained<WKWebView>>,
    feed: Receiver<Value>,
    known: RefCell<Seen>, // what the last poll had
    count: Cell<usize>,
    drawn: Cell<Option<(bool, usize)>>, // what the button shows now
    open: Cell<bool>,
    asked: Cell<bool>, // the permission prompt shows once per start
    dragging: Cell<bool>,
    drag_offset: Cell<f64>,
    drag_right: Cell<f64>,
    original: Cell<Option<NSRect>>, // Delta's frame before we narrowed it
    applied: Cell<Option<NSRect>>,  // the frame we gave it
    refused: Cell<Option<NSRect>>,  // Delta did not shrink from this frame (full screen, minimum size)
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct App;

    unsafe impl NSObjectProtocol for App {}
    unsafe impl NSApplicationDelegate for App {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, _n: &NSNotification) { self.start() }
        #[unsafe(method(applicationWillTerminate:))]
        fn terminating(&self, _n: &NSNotification) {
            if self.ivars().open.get() { self.restore() }
        }
    }
    impl App {
        #[unsafe(method(preset:))]
        fn preset(&self, m: &NSMenuItem) {
            let Some((d, _)) = system::delta_window(&DELTA_ID, self.mtm()) else { return };
            if self.ivars().open.get() { self.restore() }
            let d = system::delta_window(&DELTA_ID, self.mtm()).map_or(d, |w| w.0);
            self.set_width((d.size.width * m.tag() as f64 / 100.0).max(MIN_WIDTH));
            if self.ivars().open.get() { self.follow() } else { self.toggle() }
        }
        #[unsafe(method(reload))]
        fn reload(&self) { self.load() }
        #[unsafe(method(testNotification))]
        fn test_notification(&self) { notify("Dev Dashboard", "Notifications work.", None) }
        #[unsafe(method(zoomIn))]
        fn zoom_in(&self) { self.zoom(|z| (z + 0.1).min(2.0)) }
        #[unsafe(method(zoomOut))]
        fn zoom_out(&self) { self.zoom(|z| (z - 0.1).max(0.5)) }
        #[unsafe(method(zoomReset))]
        fn zoom_reset(&self) { self.zoom(|_| 1.0) }
    }

    // macOS can call these on another thread, so they do not touch the app's state.
    unsafe impl UNUserNotificationCenterDelegate for App {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _c: &UNUserNotificationCenter, _n: &UNNotification, done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
            type O = UNNotificationPresentationOptions;
            done.call((O::Banner | O::List | O::Sound,));
        }
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(&self, _c: &UNUserNotificationCenter, r: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            let link = r.notification().request().content().userInfo().objectForKey(&s("link"));
            if let Some(l) = link.and_then(|l| l.downcast::<NSString>().ok()) { open_url(&l.to_string()) }
            done.call(());
        }
    }

    // External and delta:// links go to the system; only local pages load in the panel.
    unsafe impl WKNavigationDelegate for App {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(&self, _w: &WKWebView, a: &WKNavigationAction, done: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            let url = unsafe { a.request() }.URL();
            let is = |v: Option<Retained<NSString>>, t: &str| v.is_some_and(|v| v.to_string() == t);
            let ours = url.as_ref().is_none_or(|u| is(u.host(), "127.0.0.1") || is(u.scheme(), "about"));
            // With no target frame the page asks for a new window: createWebView below handles that.
            if ours || unsafe { a.targetFrame() }.is_none() { return done.call((WKNavigationActionPolicy::Allow,)) }
            done.call((WKNavigationActionPolicy::Cancel,));
            if unsafe { a.navigationType() } == WKNavigationType::LinkActivated {
                NSWorkspace::sharedWorkspace().openURL(&url.unwrap());
            }
        }
        // The server restarts now and then: try again until it answers.
        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed(&self, _w: &WKWebView, _n: Option<&WKNavigation>, e: &NSError) {
            eprintln!("load failed: {}", e.localizedDescription());
            if e.code() == NSURLErrorCannotConnectToHost {
                unsafe { let _: () = msg_send![self, performSelector: sel!(reload), withObject: None::<&AnyObject>, afterDelay: 3.0f64]; }
            }
        }
        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, w: &WKWebView, _n: Option<&WKNavigation>) {
            eprintln!("loaded {}", unsafe { w.title() }.map_or(String::new(), |t| t.to_string()));
        }
    }
    unsafe impl WKUIDelegate for App {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn new_window(&self, _w: &WKWebView, _c: &WKWebViewConfiguration, a: &WKNavigationAction, _f: &WKWindowFeatures) -> Option<Retained<WKWebView>> {
            if let Some(u) = unsafe { a.request() }.URL() {
                if ["http", "https", "delta"].contains(&u.scheme().map_or(String::new(), |x| x.to_string()).as_str()) {
                    NSWorkspace::sharedWorkspace().openURL(&u);
                }
            }
            None
        }
        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, _w: &WKWebView, m: &NSString, _f: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            let a = NSAlert::new(self.mtm());
            a.setMessageText(m);
            #[allow(deprecated)]
            NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
            a.runModal();
            done.call(());
        }
    }
);

fn notify(title: &str, body: &str, link: Option<&str>) {
    let c = UNMutableNotificationContent::new();
    c.setTitle(&s(title));
    c.setBody(&s(body));
    c.setSound(Some(&UNNotificationSound::defaultSound()));
    if let Some(l) = link {
        let info = NSDictionary::from_slices(&[&*s("link")], &[&*s(l)]);
        unsafe { c.setUserInfo(info.cast_unchecked()) };
    }
    let r = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSUUID::new().UUIDString(), &c, None);
    let title = title.to_string();
    let done = RcBlock::new(move |e: *mut NSError| eprintln!("notified: {title} {}", error_text(e)));
    UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&r, Some(&done));
}
fn error_text(e: *mut NSError) -> String {
    unsafe { e.as_ref() }.map_or(String::new(), |e| e.localizedDescription().to_string())
}

impl App {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let (tx, feed) = channel();
        std::thread::spawn(move || loop {
            let get = || ureq::get(format!("{}attention", *PAGE)).config().timeout_global(Some(Duration::from_secs(8))).build().call().ok()?.body_mut().read_to_string().ok();
            if let Some(v) = get().and_then(|b| serde_json::from_str::<Value>(&b).ok()).filter(|v| v["items"].is_array()) {
                if tx.send(v).is_err() { return }
            }
            std::thread::sleep(Duration::from_secs(10));
        });
        let button: Retained<TabButton> = unsafe { msg_send![super(TabButton::alloc(mtm).set_ivars(())), initWithFrame: NSRect::ZERO] };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            tab: Panel::new(mtm), board: Panel::new(mtm), button, web: OnceCell::new(), feed, known: RefCell::new(Seen::default()), count: Cell::new(0),
            drawn: Cell::new(None), open: Cell::new(false), asked: Cell::new(false), dragging: Cell::new(false), drag_offset: Cell::new(0.0),
            drag_right: Cell::new(0.0), original: Cell::new(None), applied: Cell::new(None), refused: Cell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn start(&self) {
        let (v, mtm) = (self.ivars(), self.mtm());
        let add = |m: &NSMenu, t: &str, a: Sel, k: &str, ours: bool| {
            let i = unsafe { m.addItemWithTitle_action_keyEquivalent(&s(t), Some(a), &s(k)) };
            if ours {
                unsafe { i.setTarget(Some(self)) };
            }
            i
        };
        let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), &s("Edit")); // without this menu, Cmd+C and Cmd+V do nothing in the page
        for (t, a, k, ours) in [
            ("Cut", sel!(cut:), "x", false), ("Copy", sel!(copy:), "c", false), ("Paste", sel!(paste:), "v", false),
            ("Select All", sel!(selectAll:), "a", false),
            ("Bigger", sel!(zoomIn), "=", true), ("Smaller", sel!(zoomOut), "-", true), ("Normal Size", sel!(zoomReset), "0", true),
        ] {
            add(&edit, t, a, k, ours);
        }
        let (main, item) = (NSMenu::new(mtm), NSMenuItem::new(mtm));
        item.setSubmenu(Some(&edit));
        main.addItem(&item);
        NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));

        let b = &v.button;
        b.setBordered(false);
        b.setWantsLayer(true);
        if let Some(l) = b.layer() {
            l.setCornerRadius(6.0);
        }
        b.setContentTintColor(Some(&NSColor::whiteColor()));
        let menu = NSMenu::new(mtm);
        for (t, part) in [("Narrow", 30), ("Half", 50), ("Wide", 65)] {
            add(&menu, t, sel!(preset:), "", true).setTag(part);
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(&menu, "Reload dashboard", sel!(reload), "", true);
        add(&menu, "Test notification", sel!(testNotification), "", true);
        add(&menu, "Quit Dev Dashboard button", sel!(terminate:), "", false);
        unsafe { b.setMenu(Some(&menu)) };
        v.tab.setOpaque(false);
        v.tab.setBackgroundColor(Some(&NSColor::clearColor()));
        v.tab.setContentView(Some(b));

        system::hotkey(|| app().toggle());
        system::catch_signals();

        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.setDelegate(Some(ProtocolObject::from_ref(self)));
        let done = RcBlock::new(|ok: Bool, e: *mut NSError| eprintln!("notifications allowed: {} {}", ok.as_bool(), error_text(e)));
        center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &done);

        let tick = RcBlock::new(|_: NonNull<NSTimer>| app().tick());
        unsafe {
            let t = NSTimer::timerWithTimeInterval_repeats_block(0.3, true, &tick);
            NSRunLoop::mainRunLoop().addTimer_forMode(&t, NSRunLoopCommonModes);
        }
        self.follow();
    }

    fn tick(&self) {
        let v = self.ivars();
        let (toggle, quit) = system::signals();
        if quit {
            return NSApplication::sharedApplication(self.mtm()).terminate(None);
        }
        if toggle {
            self.toggle();
        }
        while let Ok(a) = v.feed.try_recv() {
            v.count.set(a["items"].as_array().map_or(0, Vec::len));
            let before = v.known.replace(Seen::new(&a));
            for n in news(&before, &a) {
                notify(&n.title, &n.body, n.link.as_deref());
            }
        }
        self.follow();
    }

    fn width(&self) -> f64 {
        let w = NSUserDefaults::standardUserDefaults().doubleForKey(&s("width"));
        if w > 0.0 { w } else { 720.0 }
    }
    fn set_width(&self, w: f64) {
        NSUserDefaults::standardUserDefaults().setDouble_forKey(w, &s("width"));
    }
    fn load(&self) {
        if let (Some(w), Some(u)) = (self.ivars().web.get(), NSURL::URLWithString(&s(&PAGE))) {
            unsafe { w.loadRequest(&NSURLRequest::requestWithURL(&u)) };
        }
    }
    fn zoom(&self, f: impl Fn(f64) -> f64) {
        if let Some(w) = self.ivars().web.get() {
            unsafe { w.setPageZoom(f(w.pageZoom())) };
        }
    }

    /// The usable part of the screen that shows the middle of r.
    fn screen(&self, r: NSRect) -> NSRect {
        let (x, y) = (r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0);
        let has = |f: NSRect| x >= f.origin.x && x < right(f) && y >= f.origin.y && y < f.origin.y + f.size.height;
        let all = NSScreen::screens(self.mtm());
        let hit = all.iter().find(|s| has(s.frame())).or_else(|| all.firstObject());
        hit.map_or(r, |s| s.visibleFrame())
    }

    /// Give the panel w points to the right of Delta: use free space first, then move Delta left, then narrow it.
    fn make_room(&self, d: NSRect, w: f64) -> NSRect {
        let (v, sc) = (self.ivars(), self.screen(d));
        let Some(target) = room(d, sc, w) else { return d };
        if v.refused.get() == Some(d) || NSEvent::pressedMouseButtons() != 0 {
            return d;
        }
        let Some(got) = system::set_delta(&DELTA_ID, target, self.mtm()) else { return d };
        if right(got) > right(d) - 1.0 {
            v.refused.set(Some(d));
            return got;
        }
        self.narrowed(d, got);
        got
    }
    fn narrowed(&self, before: NSRect, got: NSRect) {
        let v = self.ivars();
        v.original.set(v.original.get().or(Some(before)));
        v.applied.set(Some(got));
    }

    /// Put the button and the panel where Delta is now. This runs 3 times a second.
    fn follow(&self) {
        let v = self.ivars();
        if v.dragging.get() {
            return;
        }
        let Some((mut d, number)) = system::delta_window(&DELTA_ID, self.mtm()) else {
            v.tab.orderOut(None);
            v.board.orderOut(None);
            return;
        };
        let (front, sc, open) = (system::in_front(&DELTA_ID), self.screen(d), v.open.get());
        let w = self.width().max(MIN_WIDTH).min(sc.size.width - MIN_DELTA);
        if open && front {
            d = self.make_room(d, w);
        }
        let beside = right(d) + MIN_WIDTH <= right(sc) + 1.0;
        self.layout(d, if beside { (right(d) + w).min(right(sc)) } else { right(d) }, beside, w);
        self.draw_button();

        // Beside Delta the panel behaves like a part of its window; over Delta it must float, and only while Delta is in front.
        let level = if beside { NSNormalWindowLevel } else { NSFloatingWindowLevel };
        if v.board.level() != level {
            v.board.setLevel(level);
        }
        if open && (front || beside) {
            if beside {
                v.board.orderWindow_relativeTo(NSWindowOrderingMode::Above, number);
            } else if !v.board.isVisible() {
                v.board.orderFrontRegardless();
            }
        } else if v.board.isVisible() {
            v.board.orderOut(None);
        }
        if !front {
            v.tab.orderOut(None);
        } else if !v.tab.isVisible() {
            v.tab.orderFrontRegardless();
        }
    }

    fn draw_button(&self) {
        let v = self.ivars();
        let (open, n) = (v.open.get(), v.count.get());
        if v.drawn.replace(Some((open, n))) == Some((open, n)) {
            return;
        }
        let b = &v.button;
        let name = if open { "chevron.right" } else { "chevron.left" };
        b.setImage(NSImage::imageWithSystemSymbolName_accessibilityDescription(&s(name), Some(&s("Dev Dashboard"))).as_deref());
        let label = if n > 0 { n.to_string() } else { String::new() };
        let (white, font) = (NSColor::whiteColor(), NSFont::boldSystemFontOfSize(13.0));
        let attrs = NSDictionary::from_slices(
            unsafe { &[NSForegroundColorAttributeName, NSFontAttributeName] },
            &[white.as_super() as &AnyObject, font.as_super() as &AnyObject],
        );
        let title = unsafe { NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &s(&label), Some(&attrs)) };
        b.setAttributedTitle(&title);
        b.setImagePosition(if n > 0 { NSCellImagePosition::ImageAbove } else { NSCellImagePosition::ImageOnly });
        let color = if n > 0 { NSColor::systemOrangeColor() } else { NSColor::systemGrayColor() };
        if let Some(l) = b.layer() {
            l.setBackgroundColor(Some(&color.CGColor()));
        }
        let need = if n > 0 { format!("{n} need you.") } else { "Nothing needs you.".into() };
        b.setToolTip(Some(&s(&format!("{need} Dev Dashboard (Ctrl+Option+D). Drag to resize."))));
    }

    fn layout(&self, d: NSRect, edge: f64, beside: bool, w: f64) {
        let v = self.ivars();
        let x = if beside { right(d) } else { (d.origin.x + 60.0).max(edge - w) };
        let b = rect(x, d.origin.y, edge - x, d.size.height - if beside { 0.0 } else { 44.0 }); // over Delta, leave its title bar free
        let open = v.open.get();
        let t = rect(if open { x } else { right(d) } - 26.0, d.origin.y + d.size.height / 2.0 - 30.0, 26.0, 60.0);
        if open && v.board.frame() != b {
            v.board.setFrame_display(b, true);
        }
        if v.tab.frame() != t {
            v.tab.setFrame_display(t, true);
        }
    }

    fn drag_began(&self, x: f64) {
        let v = self.ivars();
        if !v.open.get() {
            self.toggle();
        }
        v.dragging.set(true);
        let f = v.board.frame();
        v.drag_offset.set(f.origin.x - x);
        v.drag_right.set(right(f));
    }
    fn drag(&self, x: f64) {
        let v = self.ivars();
        let Some((mut d, _)) = system::delta_window(&DELTA_ID, self.mtm()) else { return };
        let (beside, edge) = (v.board.level() == NSNormalWindowLevel, v.drag_right.get());
        let w = (edge - (x + v.drag_offset.get())).max(MIN_WIDTH).min(edge - d.origin.x - if beside { MIN_DELTA } else { 60.0 });
        if beside {
            let target = rect(d.origin.x, d.origin.y, edge - w - d.origin.x, d.size.height);
            if let Some(got) = system::set_delta(&DELTA_ID, target, self.mtm()) {
                self.narrowed(d, got);
                d = got;
            }
        }
        self.set_width(w);
        self.layout(d, edge, beside, w);
    }

    /// Give Delta its old frame back, unless the user changed it since.
    fn restore(&self) {
        let v = self.ivars();
        let now = system::delta_window(&DELTA_ID, self.mtm()).map(|w| w.0);
        if let (Some(o), Some(a), Some(d)) = (v.original.take(), v.applied.take(), now) {
            if (d.origin.x - a.origin.x).abs() < 3.0 && (d.size.width - a.size.width).abs() < 3.0 {
                system::set_delta(&DELTA_ID, o, self.mtm());
            }
        }
        v.refused.set(None);
    }

    fn make_web(&self) {
        let (v, mtm) = (self.ivars(), self.mtm());
        let web = unsafe { WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), rect(8.0, 0.0, 92.0, 100.0), &WKWebViewConfiguration::new(mtm)) };
        unsafe {
            web.setUIDelegate(Some(ProtocolObject::from_ref(self)));
            web.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
        }
        let side = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 100.0, 100.0));
        let edge: Retained<Edge> = unsafe { msg_send![super(Edge::alloc(mtm).set_ivars(())), initWithFrame: rect(0.0, 0.0, 8.0, 100.0)] };
        edge.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        web.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        side.addSubview(&web);
        side.addSubview(&edge);
        v.board.setContentView(Some(&side));
        let _ = v.web.set(web);
        self.load();
    }

    fn toggle(&self) {
        let v = self.ivars();
        if v.web.get().is_none() {
            self.make_web();
        }
        let open = !v.open.get();
        if open && !v.asked.replace(true) {
            system::ask_permission();
        }
        v.open.set(open);
        if !open {
            self.restore();
        }
        self.follow();
        if open && v.board.isVisible() {
            v.board.makeKeyWindow();
            v.board.makeFirstResponder(v.web.get().map(|w| &***w as &NSResponder));
        }
    }
}

/// Where Delta must go to leave w free points on its right. None: there is enough room already.
fn room(d: NSRect, sc: NSRect, w: f64) -> Option<NSRect> {
    if right(d) + w <= right(sc) + 1.0 {
        return None;
    }
    let width = d.size.width.min(sc.size.width - w).max(MIN_DELTA);
    Some(rect((right(sc) - w - width).max(sc.origin.x), d.origin.y, width, d.size.height))
}

fn main() {
    LazyLock::force(&DELTA_ID);
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let ns = NSApplication::sharedApplication(mtm);
    ns.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let a = App::new(mtm);
    ns.setDelegate(Some(ProtocolObject::from_ref(&*a)));
    APP.with(|c| drop(c.set(a)));
    ns.run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_moves_first_and_shrinks_only_when_needed() {
        let sc = rect(0.0, 0.0, 1500.0, 900.0);
        assert_eq!(room(rect(0.0, 0.0, 700.0, 900.0), sc, 600.0), None);
        assert_eq!(room(rect(400.0, 10.0, 800.0, 700.0), sc, 600.0), Some(rect(100.0, 10.0, 800.0, 700.0)));
        assert_eq!(room(rect(0.0, 0.0, 1500.0, 900.0), sc, 600.0), Some(rect(0.0, 0.0, 900.0, 900.0)));
        assert_eq!(room(rect(0.0, 0.0, 1500.0, 900.0), sc, 1400.0), Some(rect(0.0, 0.0, 480.0, 900.0)));
    }
}
