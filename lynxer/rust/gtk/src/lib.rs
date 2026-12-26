use lynxer_abi::{export_int, export_string, lynxer_module};
use std::cell::RefCell;
use std::ffi::{c_char, c_int, CStr, CString};
use std::ptr;

type GtkWidget = *mut std::ffi::c_void;
type GPointer = *mut std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct GtkEntryRec {
    widget: GtkWidget,
    alive: bool,
    clicked: bool,
}

thread_local! {
    static WIDGETS: RefCell<Vec<GtkEntryRec>> = const { RefCell::new(Vec::new()) };
    static INITED: RefCell<bool> = const { RefCell::new(false) };
}

extern "C" {
    fn gtk_init(argc: *mut c_int, argv: *mut *mut *mut c_char);
    fn gtk_main_iteration_do(blocking: c_int) -> c_int;
    fn gtk_events_pending() -> c_int;
    fn gtk_window_new(kind: c_int) -> GtkWidget;
    fn gtk_window_set_title(window: GtkWidget, title: *const c_char);
    fn gtk_window_set_default_size(window: GtkWidget, width: c_int, height: c_int);
    fn gtk_window_close(window: GtkWidget);
    fn gtk_widget_show(widget: GtkWidget);
    fn gtk_widget_hide(widget: GtkWidget);
    fn gtk_widget_show_all(widget: GtkWidget);
    fn gtk_widget_destroy(widget: GtkWidget);
    fn gtk_widget_set_sensitive(widget: GtkWidget, sensitive: c_int);
    fn gtk_box_new(orientation: c_int, spacing: c_int) -> GtkWidget;
    fn gtk_container_add(container: GtkWidget, widget: GtkWidget);
    fn gtk_label_new(text: *const c_char) -> GtkWidget;
    fn gtk_label_set_text(label: GtkWidget, text: *const c_char);
    fn gtk_label_get_text(label: GtkWidget) -> *const c_char;
    fn gtk_button_new_with_label(label: *const c_char) -> GtkWidget;
    fn gtk_button_get_label(button: GtkWidget) -> *const c_char;
    fn gtk_entry_new() -> GtkWidget;
    fn gtk_entry_set_text(entry: GtkWidget, text: *const c_char);
    fn gtk_entry_get_text(entry: GtkWidget) -> *const c_char;
    fn g_signal_connect_data(
        instance: GtkWidget,
        detailed_signal: *const c_char,
        c_handler: extern "C" fn(GtkWidget, GPointer),
        data: GPointer,
        destroy_data: Option<extern "C" fn(GPointer, *mut std::ffi::c_void)>,
        connect_flags: c_int,
    ) -> u64;
    fn g_object_ref_sink(obj: GtkWidget) -> GtkWidget;
    fn g_object_unref(obj: GtkWidget);
}

const GTK_WINDOW_TOPLEVEL: c_int = 0;
const GTK_ORIENTATION_HORIZONTAL: c_int = 0;
const GTK_ORIENTATION_VERTICAL: c_int = 1;

fn ensure_init() {
    INITED.with(|inited| {
        let mut inited = inited.borrow_mut();
        if *inited {
            return;
        }
        unsafe {
            let mut argc: c_int = 0;
            let mut argv: *mut *mut c_char = ptr::null_mut();
            let argv_ptr: *mut *mut *mut c_char = &mut argv;
            gtk_init(&mut argc, argv_ptr);
        }
        *inited = true;
    });
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| CString::new("").unwrap())
}

fn c_to_string(p: *const c_char) -> String {
    if p.is_null() { return String::new(); }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

fn store_widget(widget: GtkWidget) -> i64 {
    if widget.is_null() { return 0; }
    unsafe { g_object_ref_sink(widget); }
    WIDGETS.with(|w| {
        let mut w = w.borrow_mut();
        w.push(GtkEntryRec { widget, alive: true, clicked: false });
        w.len() as i64
    })
}

fn get_rec(handle: i64) -> Option<GtkEntryRec> {
    if handle <= 0 { return None; }
    WIDGETS.with(|w| {
        let w = w.borrow();
        let idx = (handle - 1) as usize;
        let rec = w.get(idx).copied()?;
        if !rec.alive || rec.widget.is_null() { None } else { Some(rec) }
    })
}

fn get_widget(handle: i64) -> Option<GtkWidget> {
    get_rec(handle).map(|r| r.widget)
}

extern "C" fn on_button_clicked(_button: GtkWidget, user_data: GPointer) {
    let handle = user_data as i64;
    if handle <= 0 { return; }
    WIDGETS.with(|w| {
        let mut w = w.borrow_mut();
        let idx = (handle - 1) as usize;
        if let Some(rec) = w.get_mut(idx) {
            if rec.alive { rec.clicked = true; }
        }
    });
}

export_int!(lynx_gtkAvailable, _args, { 1 });
export_int!(lynx_gtkInit, _args, { ensure_init(); 1 });
export_int!(lynx_gtkMainIterationDo, args, {
    ensure_init();
    unsafe { gtk_main_iteration_do(if args.int(0) != 0 { 1 } else { 0 }) as i64 }
});
export_int!(lynx_gtkEventsPending, _args, { ensure_init(); unsafe { gtk_events_pending() as i64 } });

export_int!(lynx_gtkWindowNew, args, {
    ensure_init();
    let title = cstr(args.string(0));
    unsafe {
        let win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
        if win.is_null() { return 0; }
        gtk_window_set_title(win, title.as_ptr());
        let w = args.int(1) as c_int;
        let h = args.int(2) as c_int;
        if w > 0 && h > 0 { gtk_window_set_default_size(win, w, h); }
        store_widget(win)
    }
});
export_int!(lynx_gtkWindowShow, args, { if let Some(w)=get_widget(args.int(0)) { unsafe{gtk_widget_show(w);} 1 } else {0} });
export_int!(lynx_gtkWindowHide, args, { if let Some(w)=get_widget(args.int(0)) { unsafe{gtk_widget_hide(w);} 1 } else {0} });
export_int!(lynx_gtkWindowSetTitle, args, {
    let Some(w)=get_widget(args.int(0)) else { return 0; };
    let t=cstr(args.string(1)); unsafe{gtk_window_set_title(w,t.as_ptr());} 1
});
export_int!(lynx_gtkWindowSetDefaultSize, args, {
    let Some(w)=get_widget(args.int(0)) else { return 0; };
    unsafe{gtk_window_set_default_size(w,args.int(1) as c_int,args.int(2) as c_int);} 1
});
export_int!(lynx_gtkWindowClose, args, { if let Some(w)=get_widget(args.int(0)) { unsafe{gtk_window_close(w);} 1 } else {0} });
export_int!(lynx_gtkBoxNew, args, {
    ensure_init();
    let o = args.string(0);
    let orient = if o=="horizontal" || o=="h" { GTK_ORIENTATION_HORIZONTAL } else { GTK_ORIENTATION_VERTICAL };
    unsafe { store_widget(gtk_box_new(orient, args.int(1) as c_int)) }
});
export_int!(lynx_gtkContainerAdd, args, {
    let (Some(c), Some(w)) = (get_widget(args.int(0)), get_widget(args.int(1))) else { return 0; };
    unsafe { gtk_container_add(c,w); } 1
});
export_int!(lynx_gtkLabelNew, args, { ensure_init(); let t=cstr(args.string(0)); unsafe{ store_widget(gtk_label_new(t.as_ptr())) } });
export_int!(lynx_gtkLabelSetText, args, {
    let Some(w)=get_widget(args.int(0)) else { return 0; };
    let t=cstr(args.string(1)); unsafe{gtk_label_set_text(w,t.as_ptr());} 1
});
export_string!(lynx_gtkLabelGetText, args, {
    let Some(w)=get_widget(args.int(0)) else { return String::new(); };
    unsafe { c_to_string(gtk_label_get_text(w)) }
});
export_int!(lynx_gtkButtonNew, args, {
    ensure_init();
    let t=cstr(args.string(0));
    unsafe {
        let btn = gtk_button_new_with_label(t.as_ptr());
        let handle = store_widget(btn);
        if handle > 0 {
            let sig = cstr("clicked");
            g_signal_connect_data(btn, sig.as_ptr(), on_button_clicked, handle as GPointer, None, 0);
        }
        handle
    }
});
export_string!(lynx_gtkButtonGetLabel, args, {
    let Some(w)=get_widget(args.int(0)) else { return String::new(); };
    unsafe { c_to_string(gtk_button_get_label(w)) }
});
export_int!(lynx_gtkButtonWasClicked, args, {
    let handle = args.int(0);
    WIDGETS.with(|w| {
        let mut w = w.borrow_mut();
        let idx = (handle - 1) as usize;
        if let Some(rec) = w.get_mut(idx) {
            if rec.alive { let v = rec.clicked; rec.clicked = false; return if v {1} else {0}; }
        }
        0
    })
});
export_int!(lynx_gtkEntryNew, _args, { ensure_init(); unsafe { store_widget(gtk_entry_new()) } });
export_int!(lynx_gtkEntrySetText, args, {
    let Some(w)=get_widget(args.int(0)) else { return 0; };
    let t=cstr(args.string(1)); unsafe{gtk_entry_set_text(w,t.as_ptr());} 1
});
export_string!(lynx_gtkEntryGetText, args, {
    let Some(w)=get_widget(args.int(0)) else { return String::new(); };
    unsafe { c_to_string(gtk_entry_get_text(w)) }
});
export_int!(lynx_gtkWidgetShowAll, args, { if let Some(w)=get_widget(args.int(0)) { unsafe{gtk_widget_show_all(w);} 1 } else {0} });
export_int!(lynx_gtkWidgetDestroy, args, {
    let handle = args.int(0);
    WIDGETS.with(|ws| {
        let mut ws = ws.borrow_mut();
        let idx = (handle - 1) as usize;
        if let Some(rec) = ws.get_mut(idx) {
            if rec.alive && !rec.widget.is_null() {
                unsafe { gtk_widget_destroy(rec.widget); g_object_unref(rec.widget); }
                rec.widget = ptr::null_mut(); rec.alive = false; rec.clicked = false; return 1;
            }
        }
        0
    })
});
export_int!(lynx_gtkWidgetSetSensitive, args, {
    let Some(w)=get_widget(args.int(0)) else { return 0; };
    unsafe{ gtk_widget_set_sensitive(w, if args.int(1)!=0 {1} else {0}); } 1
});

const OPS: &[(&str, &str, &str)] = &[
    ("gtkAvailable", "lynx_gtkAvailable", "cdecl:int64()"),
    ("gtkInit", "lynx_gtkInit", "cdecl:int64()"),
    ("gtkMainIterationDo", "lynx_gtkMainIterationDo", "cdecl:int64(int64)"),
    ("gtkEventsPending", "lynx_gtkEventsPending", "cdecl:int64()"),
    ("gtkWindowNew", "lynx_gtkWindowNew", "cdecl:int64(cstring,int64,int64)"),
    ("gtkWindowShow", "lynx_gtkWindowShow", "cdecl:int64(int64)"),
    ("gtkWindowHide", "lynx_gtkWindowHide", "cdecl:int64(int64)"),
    ("gtkWindowSetTitle", "lynx_gtkWindowSetTitle", "cdecl:int64(int64,cstring)"),
    ("gtkWindowSetDefaultSize", "lynx_gtkWindowSetDefaultSize", "cdecl:int64(int64,int64,int64)"),
    ("gtkWindowClose", "lynx_gtkWindowClose", "cdecl:int64(int64)"),
    ("gtkBoxNew", "lynx_gtkBoxNew", "cdecl:int64(cstring,int64)"),
    ("gtkContainerAdd", "lynx_gtkContainerAdd", "cdecl:int64(int64,int64)"),
    ("gtkLabelNew", "lynx_gtkLabelNew", "cdecl:int64(cstring)"),
    ("gtkLabelSetText", "lynx_gtkLabelSetText", "cdecl:int64(int64,cstring)"),
    ("gtkLabelGetText", "lynx_gtkLabelGetText", "cdecl:cstring(int64)"),
    ("gtkButtonNew", "lynx_gtkButtonNew", "cdecl:int64(cstring)"),
    ("gtkButtonGetLabel", "lynx_gtkButtonGetLabel", "cdecl:cstring(int64)"),
    ("gtkButtonWasClicked", "lynx_gtkButtonWasClicked", "cdecl:int64(int64)"),
    ("gtkEntryNew", "lynx_gtkEntryNew", "cdecl:int64()"),
    ("gtkEntrySetText", "lynx_gtkEntrySetText", "cdecl:int64(int64,cstring)"),
    ("gtkEntryGetText", "lynx_gtkEntryGetText", "cdecl:cstring(int64)"),
    ("gtkWidgetShowAll", "lynx_gtkWidgetShowAll", "cdecl:int64(int64)"),
    ("gtkWidgetDestroy", "lynx_gtkWidgetDestroy", "cdecl:int64(int64)"),
    ("gtkWidgetSetSensitive", "lynx_gtkWidgetSetSensitive", "cdecl:int64(int64,int64)"),
];

lynxer_module!(OPS);
