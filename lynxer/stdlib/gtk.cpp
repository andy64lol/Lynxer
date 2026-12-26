// Lynxer `gtk` stdlib backend: small GTK3 binding (optional).
// Built only via `make buildGtkStdlib` (needs pkg-config gtk+-3.0).

#include <gtk/gtk.h>

#include <cstdint>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

using RegisterFunction = int (*)(const char*, const char*, const char*);
using RegisterConstant = int (*)(const char*, std::int64_t);
using RegisterType = int (*)(const char*, const char*);

static const char* stable(std::string value) {
    thread_local std::string result;
    result = std::move(value);
    return result.c_str();
}

static std::string textOrEmpty(const char* text) {
    return text == nullptr ? std::string() : std::string(text);
}

struct GtkEntryRec {
    GtkWidget* widget = nullptr;
    bool alive = false;
    bool clicked = false;
};

static std::vector<GtkEntryRec> g_widgets;
static bool g_gtk_inited = false;

static int storeWidget(GtkWidget* widget) {
    if (widget == nullptr) return 0;
    g_object_ref_sink(widget); // own floating refs safely
    g_widgets.push_back(GtkEntryRec{widget, true, false});
    return static_cast<int>(g_widgets.size()); // 1-based
}

static GtkEntryRec* getRec(int handle) {
    if (handle <= 0) return nullptr;
    std::size_t idx = static_cast<std::size_t>(handle - 1);
    if (idx >= g_widgets.size()) return nullptr;
    if (!g_widgets[idx].alive || g_widgets[idx].widget == nullptr) return nullptr;
    return &g_widgets[idx];
}

static GtkWidget* getWidget(int handle) {
    GtkEntryRec* rec = getRec(handle);
    return rec ? rec->widget : nullptr;
}

static void onButtonClicked(GtkButton* /*button*/, gpointer userData) {
    int handle = static_cast<int>(reinterpret_cast<std::intptr_t>(userData));
    GtkEntryRec* rec = getRec(handle);
    if (rec) rec->clicked = true;
}

static void ensureInit() {
    if (g_gtk_inited) return;
    int argc = 0;
    char** argv = nullptr;
    gtk_init(&argc, &argv);
    g_gtk_inited = true;
}

extern "C" {

int lynx_gtkAvailable(void) { return 1; }

int lynx_gtkInit(void) {
    ensureInit();
    return g_gtk_inited ? 1 : 0;
}

int lynx_gtkMainIterationDo(int blocking) {
    ensureInit();
    return gtk_main_iteration_do(blocking != 0) ? 1 : 0;
}

int lynx_gtkEventsPending(void) {
    ensureInit();
    return gtk_events_pending() ? 1 : 0;
}

int lynx_gtkWindowNew(const char* title, int width, int height) {
    ensureInit();
    GtkWidget* win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    if (win == nullptr) return 0;
    gtk_window_set_title(GTK_WINDOW(win), textOrEmpty(title).c_str());
    if (width > 0 && height > 0) gtk_window_set_default_size(GTK_WINDOW(win), width, height);
    g_signal_connect(win, "destroy", G_CALLBACK(gtk_widget_hide), nullptr);
    return storeWidget(win);
}

int lynx_gtkWindowShow(int handle) {
    GtkWidget* w = getWidget(handle);
    if (!w) return 0;
    gtk_widget_show(w);
    return 1;
}

int lynx_gtkWindowHide(int handle) {
    GtkWidget* w = getWidget(handle);
    if (!w) return 0;
    gtk_widget_hide(w);
    return 1;
}

int lynx_gtkWindowSetTitle(int handle, const char* title) {
    GtkWidget* w = getWidget(handle);
    if (!w || !GTK_IS_WINDOW(w)) return 0;
    gtk_window_set_title(GTK_WINDOW(w), textOrEmpty(title).c_str());
    return 1;
}

int lynx_gtkWindowSetDefaultSize(int handle, int width, int height) {
    GtkWidget* w = getWidget(handle);
    if (!w || !GTK_IS_WINDOW(w)) return 0;
    gtk_window_set_default_size(GTK_WINDOW(w), width, height);
    return 1;
}

int lynx_gtkWindowClose(int handle) {
    GtkWidget* w = getWidget(handle);
    if (!w || !GTK_IS_WINDOW(w)) return 0;
    gtk_window_close(GTK_WINDOW(w));
    return 1;
}

int lynx_gtkBoxNew(const char* orientation, int spacing) {
    ensureInit();
    std::string o = textOrEmpty(orientation);
    GtkOrientation orient = (o == "horizontal" || o == "h") ? GTK_ORIENTATION_HORIZONTAL : GTK_ORIENTATION_VERTICAL;
    GtkWidget* box = gtk_box_new(orient, spacing);
    return storeWidget(box);
}

int lynx_gtkContainerAdd(int container, int widget) {
    GtkWidget* c = getWidget(container);
    GtkWidget* w = getWidget(widget);
    if (!c || !w || !GTK_IS_CONTAINER(c)) return 0;
    gtk_container_add(GTK_CONTAINER(c), w);
    return 1;
}

int lynx_gtkLabelNew(const char* text) {
    ensureInit();
    GtkWidget* w = gtk_label_new(textOrEmpty(text).c_str());
    return storeWidget(w);
}

int lynx_gtkLabelSetText(int handle, const char* text) {
    GtkWidget* w = getWidget(handle);
    if (!w || !GTK_IS_LABEL(w)) return 0;
    gtk_label_set_text(GTK_LABEL(w), textOrEmpty(text).c_str());
    return 1;
}

const char* lynx_gtkLabelGetText(int handle) {
    GtkWidget* w = getWidget(handle);
    if (!w || !GTK_IS_LABEL(w)) return stable("");
    const char* t = gtk_label_get_text(GTK_LABEL(w));
    return stable(textOrEmpty(t));
}

int lynx_gtkButtonNew(const char* label) {
    ensureInit();
    GtkWidget* w = gtk_button_new_with_label(textOrEmpty(label).c_str());
    int handle = storeWidget(w);
    if (handle > 0) {
        g_signal_connect(w, "clicked", G_CALLBACK(onButtonClicked), reinterpret_cast<gpointer>(static_cast<std::intptr_t>(handle)));
    }
    return handle;
}

const char* lynx_gtkButtonGetLabel(int handle) {
    GtkWidget* w = getWidget(handle);
    if (!w || !GTK_IS_BUTTON(w)) return stable("");
    const char* t = gtk_button_get_label(GTK_BUTTON(w));
    return stable(textOrEmpty(t));
}

int lynx_gtkButtonWasClicked(int handle) {
    GtkEntryRec* rec = getRec(handle);
    if (!rec) return 0;
    bool v = rec->clicked;
    rec->clicked = false;
    return v ? 1 : 0;
}

int lynx_gtkEntryNew(void) {
    ensureInit();
    GtkWidget* w = gtk_entry_new();
    return storeWidget(w);
}

int lynx_gtkEntrySetText(int handle, const char* text) {
    GtkWidget* w = getWidget(handle);
    if (!w || !GTK_IS_ENTRY(w)) return 0;
    gtk_entry_set_text(GTK_ENTRY(w), textOrEmpty(text).c_str());
    return 1;
}

const char* lynx_gtkEntryGetText(int handle) {
    GtkWidget* w = getWidget(handle);
    if (!w || !GTK_IS_ENTRY(w)) return stable("");
    const char* t = gtk_entry_get_text(GTK_ENTRY(w));
    return stable(textOrEmpty(t));
}

int lynx_gtkWidgetShowAll(int handle) {
    GtkWidget* w = getWidget(handle);
    if (!w) return 0;
    gtk_widget_show_all(w);
    return 1;
}

int lynx_gtkWidgetDestroy(int handle) {
    GtkEntryRec* rec = getRec(handle);
    if (!rec) return 0;
    gtk_widget_destroy(rec->widget);
    g_object_unref(rec->widget);
    rec->widget = nullptr;
    rec->alive = false;
    rec->clicked = false;
    return 1;
}

int lynx_gtkWidgetSetSensitive(int handle, int sensitive) {
    GtkWidget* w = getWidget(handle);
    if (!w) return 0;
    gtk_widget_set_sensitive(w, sensitive != 0);
    return 1;
}

int lynxer_module_init_v1(RegisterFunction function,
                                     RegisterConstant, RegisterType) {
    return function("gtkAvailable", "lynx_gtkAvailable", "cdecl:int64()") &&
           function("gtkInit", "lynx_gtkInit", "cdecl:int64()") &&
           function("gtkMainIterationDo", "lynx_gtkMainIterationDo", "cdecl:int64(int64)") &&
           function("gtkEventsPending", "lynx_gtkEventsPending", "cdecl:int64()") &&
           function("gtkWindowNew", "lynx_gtkWindowNew", "cdecl:int64(cstring,int64,int64)") &&
           function("gtkWindowShow", "lynx_gtkWindowShow", "cdecl:int64(int64)") &&
           function("gtkWindowHide", "lynx_gtkWindowHide", "cdecl:int64(int64)") &&
           function("gtkWindowSetTitle", "lynx_gtkWindowSetTitle", "cdecl:int64(int64,cstring)") &&
           function("gtkWindowSetDefaultSize", "lynx_gtkWindowSetDefaultSize", "cdecl:int64(int64,int64,int64)") &&
           function("gtkWindowClose", "lynx_gtkWindowClose", "cdecl:int64(int64)") &&
           function("gtkBoxNew", "lynx_gtkBoxNew", "cdecl:int64(cstring,int64)") &&
           function("gtkContainerAdd", "lynx_gtkContainerAdd", "cdecl:int64(int64,int64)") &&
           function("gtkLabelNew", "lynx_gtkLabelNew", "cdecl:int64(cstring)") &&
           function("gtkLabelSetText", "lynx_gtkLabelSetText", "cdecl:int64(int64,cstring)") &&
           function("gtkLabelGetText", "lynx_gtkLabelGetText", "cdecl:cstring(int64)") &&
           function("gtkButtonNew", "lynx_gtkButtonNew", "cdecl:int64(cstring)") &&
           function("gtkButtonGetLabel", "lynx_gtkButtonGetLabel", "cdecl:cstring(int64)") &&
           function("gtkButtonWasClicked", "lynx_gtkButtonWasClicked", "cdecl:int64(int64)") &&
           function("gtkEntryNew", "lynx_gtkEntryNew", "cdecl:int64()") &&
           function("gtkEntrySetText", "lynx_gtkEntrySetText", "cdecl:int64(int64,cstring)") &&
           function("gtkEntryGetText", "lynx_gtkEntryGetText", "cdecl:cstring(int64)") &&
           function("gtkWidgetShowAll", "lynx_gtkWidgetShowAll", "cdecl:int64(int64)") &&
           function("gtkWidgetDestroy", "lynx_gtkWidgetDestroy", "cdecl:int64(int64)") &&
           function("gtkWidgetSetSensitive", "lynx_gtkWidgetSetSensitive", "cdecl:int64(int64,int64)")
               ? 0
               : 1;
}

} // extern "C"
