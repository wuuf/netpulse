//! Menüleiste und Einstellungsfenster für macOS.

use block2::RcBlock;
use netpulse::app::{App, Setting};
use netpulse::config::{Config, TextColor};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSButton, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSFontAttributeName, NSFontWeightMedium,
    NSForegroundColorAttributeName, NSGridCellPlacement, NSGridView, NSImage, NSMenu,
    NSMenuDelegate, NSMenuItem, NSPopUpButton, NSStatusBar, NSStatusItem, NSStringDrawing,
    NSTextField, NSVariableStatusItemLength, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    ns_string, NSArray, NSAttributedStringKey, NSDictionary, NSObject, NSObjectProtocol, NSPoint,
    NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer,
};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use std::cell::{OnceCell, RefCell};

struct Settings {
    window: Retained<NSWindow>,
    popups: Vec<Retained<NSPopUpButton>>,
    symbols: Retained<NSButton>,
    autostart: Retained<NSButton>,
}

struct Ivars {
    app: RefCell<App>,
    item: OnceCell<Retained<NSStatusItem>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    /// Zuletzt gezeichnete Zeilen; unverändert wird nicht neu gezeichnet.
    shown: RefCell<Vec<String>>,
    settings: OnceCell<Settings>,
    adapters: RefCell<Vec<(Option<String>, String)>>,
}

define_class!(
    // SAFETY: NSObject stellt keine Anforderungen an Unterklassen, kein Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NetPulseController"]
    #[ivars = Ivars]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSMenuDelegate for Controller {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            self.ivars().app.borrow_mut().refresh_details();
            self.fill_menu(menu);
        }
    }

    impl Controller {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: Option<&AnyObject>) {
            self.ivars().app.borrow_mut().tick();
            self.redraw(false);
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            let settings = self.ivars().settings.get_or_init(|| self.build_settings());
            self.sync_settings(settings);
            if !settings.window.isVisible() {
                settings.window.center();
            }
            #[allow(deprecated)] // activate() gibt es erst ab macOS 14.
            NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
            settings.window.makeKeyAndOrderFront(None);
        }

        #[unsafe(method(popupChanged:))]
        fn popup_changed(&self, sender: &NSPopUpButton) {
            let Some(setting) = Setting::ALL.get(sender.tag() as usize).copied() else { return };
            let index = sender.indexOfSelectedItem().max(0) as usize;
            let result = {
                let adapters = self.ivars().adapters.borrow();
                self.ivars().app.borrow_mut().choose(setting, index, &adapters)
            };
            if setting == Setting::Interval {
                self.start_timer();
            }
            self.redraw(true);
            self.report(result);
        }

        #[unsafe(method(symbolsChanged:))]
        fn symbols_changed(&self, sender: &NSButton) {
            let show = sender.state() == NSControlStateValueOn;
            let result = self.ivars().app.borrow_mut().set_show_symbols(show);
            self.redraw(true);
            self.report(result);
        }

        #[unsafe(method(autostartChanged:))]
        fn autostart_changed(&self, sender: &NSButton) {
            // SAFETY: Aufrufe ohne besondere Voraussetzungen.
            let result = unsafe {
                let service = SMAppService::mainAppService();
                if sender.state() == NSControlStateValueOn {
                    service.registerAndReturnError()
                } else {
                    service.unregisterAndReturnError()
                }
            };
            if let Err(error) = result {
                self.alert("Autostart ließ sich nicht ändern", &error.localizedDescription());
            } else if autostart_status() == SMAppServiceStatus::RequiresApproval {
                self.alert(
                    "Autostart muss noch erlaubt werden",
                    ns_string!("Erlaube NetPulse in den Systemeinstellungen unter Allgemein > Anmeldeobjekte."),
                );
            }
            sender.setState(checkbox(autostart_enabled()));
        }
    }
);

fn checkbox(on: bool) -> objc2_app_kit::NSControlStateValue {
    if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}

fn autostart_status() -> SMAppServiceStatus {
    // SAFETY: Reine Abfragen.
    unsafe { SMAppService::mainAppService().status() }
}

fn autostart_enabled() -> bool {
    autostart_status() == SMAppServiceStatus::Enabled
}

/// Zeichnet die Zeilen als Bild: nur so passen zwei Zeilen genau in die Menüleiste.
/// Der Zeichenblock läuft je Bildschirmauflösung, das Ergebnis bleibt auf Retina scharf.
fn render(lines: &[String], color: TextColor) -> Retained<NSImage> {
    let two_lines = lines.len() > 1;
    let size = if two_lines { 9.0 } else { 12.0 };
    let font = NSFont::monospacedSystemFontOfSize_weight(size, unsafe { NSFontWeightMedium });
    let ink = match color {
        TextColor::Light => NSColor::whiteColor(),
        TextColor::System | TextColor::Dark => NSColor::blackColor(),
    };
    // SAFETY: Schlüssel und Werttypen passen zusammen.
    let attributes: Retained<NSDictionary<NSAttributedStringKey, AnyObject>> = unsafe {
        NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[font.as_ref() as &AnyObject, ink.as_ref() as &AnyObject],
        )
    };
    let lines: Vec<_> = lines.iter().map(|l| NSString::from_str(l)).collect();
    // SAFETY: attributes ist wie oben gültig.
    let sizes: Vec<NSSize> = lines
        .iter()
        .map(|l| unsafe { l.sizeWithAttributes(Some(&attributes)) })
        .collect();
    let width = sizes.iter().fold(0.0_f64, |w, s| w.max(s.width)).ceil();
    let (height, step) = if two_lines { (22.0, 10.0) } else { (22.0, 0.0) };
    let block_height = sizes.first().map_or(0.0, |s| s.height) + step;
    let top = (height + block_height) / 2.0;
    let line_height = sizes.first().map_or(0.0, |s| s.height);
    let draw = RcBlock::new(move |_rect: NSRect| {
        for (index, line) in lines.iter().enumerate() {
            let y = top - line_height - step * index as f64;
            // SAFETY: Es gibt einen aktuellen Grafikkontext, attributes ist gültig.
            unsafe { line.drawAtPoint_withAttributes(NSPoint::new(0.0, y), Some(&attributes)) };
        }
        Bool::YES
    });
    let image =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(width, height), false, &draw);
    // Als Vorlage färbt macOS das Bild passend zu Hell, Dunkel und Hintergrundbild.
    image.setTemplate(color == TextColor::System);
    image
}

impl Controller {
    fn new(mtm: MainThreadMarker, app: App) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            app: RefCell::new(app),
            item: OnceCell::new(),
            timer: RefCell::new(None),
            shown: RefCell::new(Vec::new()),
            settings: OnceCell::new(),
            adapters: RefCell::new(Vec::new()),
        });
        // SAFETY: init von NSObject.
        unsafe { msg_send![super(this), init] }
    }

    fn start(&self) {
        let mtm = self.mtm();
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        item.setAutosaveName(Some(ns_string!("NetPulse")));
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        menu.setDelegate(Some(ProtocolObject::from_ref(self)));
        item.setMenu(Some(&menu));
        let _ = self.ivars().item.set(item);
        self.redraw(true);
        self.start_timer();
    }

    fn start_timer(&self) {
        let seconds = self.ivars().app.borrow().interval().as_secs_f64();
        // SAFETY: tick: existiert und nimmt ein Objekt; der Controller lebt bis Programmende.
        let timer = unsafe {
            NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                seconds,
                self,
                sel!(tick:),
                None,
                true,
            )
        };
        // Spielraum lässt macOS Weckvorgänge bündeln und spart Energie.
        timer.setTolerance(seconds * 0.1);
        // SAFETY: Common Modes: die Anzeige läuft bei geöffnetem Menü weiter.
        unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        if let Some(old) = self.ivars().timer.borrow_mut().replace(timer) {
            old.invalidate();
        }
    }

    fn redraw(&self, force: bool) {
        let ivars = self.ivars();
        let Some(item) = ivars.item.get() else { return };
        let Some(button) = item.button(self.mtm()) else {
            return;
        };
        let app = ivars.app.borrow();
        let lines = app.lines();
        if !force && *ivars.shown.borrow() == lines {
            return;
        }
        let image = render(&lines, app.config.text_color);
        // Feste Breite: sonst berechnet AppKit bei jedem Bild das Layout neu.
        let length = image.size().width + 8.0;
        if item.length() != length {
            item.setLength(length);
        }
        button.setImage(Some(&image));
        let summary = NSString::from_str(&app.summary());
        // SAFETY: NSStatusBarButton implementiert NSAccessibility.
        let _: () = unsafe { msg_send![&*button, setAccessibilityLabel: &*summary] };
        *ivars.shown.borrow_mut() = lines;
    }

    fn fill_menu(&self, menu: &NSMenu) {
        let mtm = self.mtm();
        menu.removeAllItems();
        let add = |title: &str, action: Option<objc2::runtime::Sel>, key: &NSString| {
            // SAFETY: Alle übergebenen Selektoren existieren.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    action,
                    key,
                )
            };
            item.setEnabled(action.is_some());
            menu.addItem(&item);
            item
        };
        for line in self.ivars().app.borrow().details() {
            add(&line, None, ns_string!(""));
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let settings = add(
            "Einstellungen …",
            Some(sel!(openSettings:)),
            ns_string!(","),
        );
        // SAFETY: Der Controller implementiert openSettings:.
        unsafe { settings.setTarget(Some(self)) };
        add("NetPulse beenden", Some(sel!(terminate:)), ns_string!("q"));
    }

    fn build_settings(&self) -> Settings {
        let mtm = self.mtm();
        let target: &AnyObject = self;
        let mut rows: Vec<Retained<NSArray<NSView>>> = Vec::new();
        let mut popups = Vec::new();
        for (tag, setting) in Setting::ALL.into_iter().enumerate() {
            let label = NSTextField::labelWithString(&NSString::from_str(setting.label()), mtm);
            let popup = NSPopUpButton::new(mtm);
            popup.setTag(tag as isize);
            // SAFETY: popupChanged: existiert und nimmt den Sender.
            unsafe {
                popup.setTarget(Some(target));
                popup.setAction(Some(sel!(popupChanged:)));
            }
            popup
                .widthAnchor()
                .constraintEqualToConstant(260.0)
                .setActive(true);
            rows.push(NSArray::from_slice(&[
                &**label as &NSView,
                &***popup as &NSView,
            ]));
            popups.push(popup);
        }
        let mut check = |title: &NSString, action| {
            // SAFETY: Der Selektor existiert und nimmt den Sender.
            let button = unsafe {
                NSButton::checkboxWithTitle_target_action(title, Some(target), Some(action), mtm)
            };
            let empty = empty_cell();
            rows.push(NSArray::from_slice(&[&*empty, &**button as &NSView]));
            button
        };
        let symbols = check(
            ns_string!("Symbole ↓ und ↑ anzeigen"),
            sel!(symbolsChanged:),
        );
        let autostart = check(
            ns_string!("Bei Systemstart automatisch ausführen"),
            sel!(autostartChanged:),
        );

        let grid = NSGridView::gridViewWithViews(&NSArray::from_retained_slice(&rows), mtm);
        grid.setRowSpacing(10.0);
        grid.setColumnSpacing(8.0);
        grid.columnAtIndex(0)
            .setXPlacement(NSGridCellPlacement::Trailing);
        grid.setTranslatesAutoresizingMaskIntoConstraints(false);

        // SAFETY: Das Fenster gibt sich beim Schließen nicht selbst frei, siehe unten.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(440.0, 300.0)),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                true,
            )
        };
        // SAFETY: Wir halten das Fenster über Retained.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("NetPulse – Einstellungen"));
        if let Some(content) = window.contentView() {
            content.addSubview(&grid);
            for constraint in [
                grid.topAnchor()
                    .constraintEqualToAnchor_constant(&content.topAnchor(), 20.0),
                grid.leadingAnchor()
                    .constraintEqualToAnchor_constant(&content.leadingAnchor(), 20.0),
                content
                    .trailingAnchor()
                    .constraintEqualToAnchor_constant(&grid.trailingAnchor(), 20.0),
                content
                    .bottomAnchor()
                    .constraintEqualToAnchor_constant(&grid.bottomAnchor(), 20.0),
            ] {
                constraint.setActive(true);
            }
        }
        Settings {
            window,
            popups,
            symbols,
            autostart,
        }
    }

    fn sync_settings(&self, settings: &Settings) {
        self.ivars().app.borrow_mut().refresh_details();
        let app = self.ivars().app.borrow();
        let adapters = app.adapters();
        for (setting, popup) in Setting::ALL.into_iter().zip(&settings.popups) {
            let (labels, index) = app.options(setting, &adapters);
            popup.removeAllItems();
            for label in labels {
                popup.addItemWithTitle(&NSString::from_str(&label));
            }
            popup.selectItemAtIndex(index as isize);
        }
        settings.symbols.setState(checkbox(app.config.show_symbols));
        settings.autostart.setState(checkbox(autostart_enabled()));
        *self.ivars().adapters.borrow_mut() = adapters;
    }

    fn report(&self, result: std::io::Result<()>) {
        if let Err(error) = result {
            self.alert(
                "Einstellungen ließen sich nicht speichern",
                &NSString::from_str(&error.to_string()),
            );
        }
    }

    fn alert(&self, title: &str, text: &NSString) {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(text);
        alert.runModal();
    }
}

fn empty_cell() -> Retained<NSView> {
    // SAFETY: Liefert den gemeinsamen Platzhalter für leere Zellen.
    unsafe { msg_send![objc2::class!(NSGridCell), emptyContentView] }
}

pub fn run() {
    let mtm = MainThreadMarker::new().expect("main läuft auf dem Hauptthread");
    let application = NSApplication::sharedApplication(mtm);
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let controller = Controller::new(mtm, App::new(Config::load()));
    controller.start();
    application.run();
}
