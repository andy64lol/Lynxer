use lynxer_abi::{export_int, export_string, lynxer_module};
use std::ffi::{c_char, CStr, CString};

extern "C" {
    fn qtshimAvailable() -> i64;
    fn qtshimAppInit() -> i64;
    fn qtshimProcessEvents(max_ms: i64) -> i64;
    fn qtshimAppQuit() -> i64;
    fn qtshimWidgetNew() -> i64;
    fn qtshimWindowNew(title: *const c_char, width: i64, height: i64) -> i64;
    fn qtshimWidgetShow(handle: i64) -> i64;
    fn qtshimWidgetHide(handle: i64) -> i64;
    fn qtshimWidgetClose(handle: i64) -> i64;
    fn qtshimWidgetSetWindowTitle(handle: i64, title: *const c_char) -> i64;
    fn qtshimWidgetResize(handle: i64, width: i64, height: i64) -> i64;
    fn qtshimWidgetSetEnabled(handle: i64, enabled: i64) -> i64;
    fn qtshimVboxNew(parent: i64) -> i64;
    fn qtshimLayoutAddWidget(layout: i64, widget: i64) -> i64;
    fn qtshimWidgetSetLayout(widget: i64, layout: i64) -> i64;
    fn qtshimLabelNew(text: *const c_char, parent: i64) -> i64;
    fn qtshimLabelSetText(handle: i64, text: *const c_char) -> i64;
    fn qtshimLabelText(handle: i64) -> *const c_char;
    fn qtshimButtonNew(text: *const c_char, parent: i64) -> i64;
    fn qtshimButtonText(handle: i64) -> *const c_char;
    fn qtshimButtonWasClicked(handle: i64) -> i64;
    fn qtshimLineEditNew(parent: i64) -> i64;
    fn qtshimLineEditSetText(handle: i64, text: *const c_char) -> i64;
    fn qtshimLineEditText(handle: i64) -> *const c_char;
}

fn cstr(s: &str) -> CString { CString::new(s).unwrap_or_else(|_| CString::new("").unwrap()) }
fn c_to_string(p: *const c_char) -> String {
    if p.is_null() { return String::new(); }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

export_int!(lynx_qtAvailable, _args, { unsafe { qtshimAvailable() } });
export_int!(lynx_qtAppInit, _args, { unsafe { qtshimAppInit() } });
export_int!(lynx_qtProcessEvents, args, { unsafe { qtshimProcessEvents(args.int(0)) } });
export_int!(lynx_qtAppQuit, _args, { unsafe { qtshimAppQuit() } });
export_int!(lynx_qtWidgetNew, _args, { unsafe { qtshimWidgetNew() } });
export_int!(lynx_qtWindowNew, args, { let t=cstr(args.string(0)); unsafe { qtshimWindowNew(t.as_ptr(), args.int(1), args.int(2)) } });
export_int!(lynx_qtWidgetShow, args, { unsafe { qtshimWidgetShow(args.int(0)) } });
export_int!(lynx_qtWidgetHide, args, { unsafe { qtshimWidgetHide(args.int(0)) } });
export_int!(lynx_qtWidgetClose, args, { unsafe { qtshimWidgetClose(args.int(0)) } });
export_int!(lynx_qtWidgetSetWindowTitle, args, { let t=cstr(args.string(1)); unsafe { qtshimWidgetSetWindowTitle(args.int(0), t.as_ptr()) } });
export_int!(lynx_qtWidgetResize, args, { unsafe { qtshimWidgetResize(args.int(0), args.int(1), args.int(2)) } });
export_int!(lynx_qtWidgetSetEnabled, args, { unsafe { qtshimWidgetSetEnabled(args.int(0), args.int(1)) } });
export_int!(lynx_qtVboxNew, args, { unsafe { qtshimVboxNew(args.int(0)) } });
export_int!(lynx_qtLayoutAddWidget, args, { unsafe { qtshimLayoutAddWidget(args.int(0), args.int(1)) } });
export_int!(lynx_qtWidgetSetLayout, args, { unsafe { qtshimWidgetSetLayout(args.int(0), args.int(1)) } });
export_int!(lynx_qtLabelNew, args, { let t=cstr(args.string(0)); unsafe { qtshimLabelNew(t.as_ptr(), args.int(1)) } });
export_int!(lynx_qtLabelSetText, args, { let t=cstr(args.string(1)); unsafe { qtshimLabelSetText(args.int(0), t.as_ptr()) } });
export_string!(lynx_qtLabelText, args, { unsafe { c_to_string(qtshimLabelText(args.int(0))) } });
export_int!(lynx_qtButtonNew, args, { let t=cstr(args.string(0)); unsafe { qtshimButtonNew(t.as_ptr(), args.int(1)) } });
export_string!(lynx_qtButtonText, args, { unsafe { c_to_string(qtshimButtonText(args.int(0))) } });
export_int!(lynx_qtButtonWasClicked, args, { unsafe { qtshimButtonWasClicked(args.int(0)) } });
export_int!(lynx_qtLineEditNew, args, { unsafe { qtshimLineEditNew(args.int(0)) } });
export_int!(lynx_qtLineEditSetText, args, { let t=cstr(args.string(1)); unsafe { qtshimLineEditSetText(args.int(0), t.as_ptr()) } });
export_string!(lynx_qtLineEditText, args, { unsafe { c_to_string(qtshimLineEditText(args.int(0))) } });

const OPS: &[(&str, &str, &str)] = &[
    ("qtAvailable", "lynx_qtAvailable", "cdecl:int64()"),
    ("qtAppInit", "lynx_qtAppInit", "cdecl:int64()"),
    ("qtProcessEvents", "lynx_qtProcessEvents", "cdecl:int64(int64)"),
    ("qtAppQuit", "lynx_qtAppQuit", "cdecl:int64()"),
    ("qtWidgetNew", "lynx_qtWidgetNew", "cdecl:int64()"),
    ("qtWindowNew", "lynx_qtWindowNew", "cdecl:int64(cstring,int64,int64)"),
    ("qtWidgetShow", "lynx_qtWidgetShow", "cdecl:int64(int64)"),
    ("qtWidgetHide", "lynx_qtWidgetHide", "cdecl:int64(int64)"),
    ("qtWidgetClose", "lynx_qtWidgetClose", "cdecl:int64(int64)"),
    ("qtWidgetSetWindowTitle", "lynx_qtWidgetSetWindowTitle", "cdecl:int64(int64,cstring)"),
    ("qtWidgetResize", "lynx_qtWidgetResize", "cdecl:int64(int64,int64,int64)"),
    ("qtWidgetSetEnabled", "lynx_qtWidgetSetEnabled", "cdecl:int64(int64,int64)"),
    ("qtVboxNew", "lynx_qtVboxNew", "cdecl:int64(int64)"),
    ("qtLayoutAddWidget", "lynx_qtLayoutAddWidget", "cdecl:int64(int64,int64)"),
    ("qtWidgetSetLayout", "lynx_qtWidgetSetLayout", "cdecl:int64(int64,int64)"),
    ("qtLabelNew", "lynx_qtLabelNew", "cdecl:int64(cstring,int64)"),
    ("qtLabelSetText", "lynx_qtLabelSetText", "cdecl:int64(int64,cstring)"),
    ("qtLabelText", "lynx_qtLabelText", "cdecl:cstring(int64)"),
    ("qtButtonNew", "lynx_qtButtonNew", "cdecl:int64(cstring,int64)"),
    ("qtButtonText", "lynx_qtButtonText", "cdecl:cstring(int64)"),
    ("qtButtonWasClicked", "lynx_qtButtonWasClicked", "cdecl:int64(int64)"),
    ("qtLineEditNew", "lynx_qtLineEditNew", "cdecl:int64(int64)"),
    ("qtLineEditSetText", "lynx_qtLineEditSetText", "cdecl:int64(int64,cstring)"),
    ("qtLineEditText", "lynx_qtLineEditText", "cdecl:cstring(int64)"),
];

lynxer_module!(OPS);
