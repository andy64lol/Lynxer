// Lynxer `qt` stdlib backend: small Qt5 Widgets binding (optional).
// Built only via `make buildQtStdlib` (needs pkg-config Qt5Widgets).

#include <QApplication>
#include <QBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QWidget>

#include <cstdint>
#include <memory>
#include <string>
#include <unordered_map>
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

struct QtRec {
    QObject* obj = nullptr;
    bool alive = false;
    bool clicked = false;
};

static std::vector<QtRec> g_objs;
static std::unique_ptr<QApplication> g_app;
static int g_argc = 0;
static char** g_argv = nullptr;

static int storeObj(QObject* obj) {
    if (!obj) return 0;
    g_objs.push_back(QtRec{obj, true, false});
    return static_cast<int>(g_objs.size());
}

static QtRec* getRec(int handle) {
    if (handle <= 0) return nullptr;
    std::size_t idx = static_cast<std::size_t>(handle - 1);
    if (idx >= g_objs.size()) return nullptr;
    if (!g_objs[idx].alive || g_objs[idx].obj == nullptr) return nullptr;
    return &g_objs[idx];
}

template <typename T>
static T* getAs(int handle) {
    QtRec* rec = getRec(handle);
    if (!rec) return nullptr;
    return qobject_cast<T*>(rec->obj);
}

static void ensureApp() {
    if (g_app) return;
    static char appName[] = "lynxer-qt";
    static char* argv[] = {appName, nullptr};
    g_argc = 1;
    g_argv = argv;
    g_app = std::make_unique<QApplication>(g_argc, g_argv);
}

extern "C" {

int lynx_qtAvailable(void) { return 1; }

int lynx_qtAppInit(void) {
    ensureApp();
    return g_app ? 1 : 0;
}

int lynx_qtProcessEvents(int maxMs) {
    ensureApp();
    if (!g_app) return 0;
    if (maxMs > 0) QCoreApplication::processEvents(QEventLoop::AllEvents, maxMs);
    else QCoreApplication::processEvents();
    return 1;
}

int lynx_qtAppQuit(void) {
    if (!g_app) return 0;
    QCoreApplication::quit();
    return 1;
}

int lynx_qtWidgetNew(void) {
    ensureApp();
    QWidget* w = new QWidget();
    return storeObj(w);
}

int lynx_qtWindowNew(const char* title, int width, int height) {
    ensureApp();
    QWidget* w = new QWidget();
    w->setWindowTitle(QString::fromUtf8(textOrEmpty(title).c_str()));
    if (width > 0 && height > 0) w->resize(width, height);
    return storeObj(w);
}

int lynx_qtWidgetShow(int handle) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->show();
    return 1;
}

int lynx_qtWidgetHide(int handle) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->hide();
    return 1;
}

int lynx_qtWidgetClose(int handle) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->close();
    return 1;
}

int lynx_qtWidgetSetWindowTitle(int handle, const char* title) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->setWindowTitle(QString::fromUtf8(textOrEmpty(title).c_str()));
    return 1;
}

int lynx_qtWidgetResize(int handle, int width, int height) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->resize(width, height);
    return 1;
}

int lynx_qtWidgetSetEnabled(int handle, int enabled) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->setEnabled(enabled != 0);
    return 1;
}

int lynx_qtVboxNew(int parent) {
    ensureApp();
    QWidget* p = getAs<QWidget>(parent);
    QVBoxLayout* layout = new QVBoxLayout(p);
    return storeObj(layout);
}

int lynx_qtLayoutAddWidget(int layoutHandle, int widgetHandle) {
    QBoxLayout* layout = getAs<QBoxLayout>(layoutHandle);
    QWidget* w = getAs<QWidget>(widgetHandle);
    if (!layout || !w) return 0;
    layout->addWidget(w);
    return 1;
}

int lynx_qtWidgetSetLayout(int widgetHandle, int layoutHandle) {
    QWidget* w = getAs<QWidget>(widgetHandle);
    QLayout* l = getAs<QLayout>(layoutHandle);
    if (!w || !l) return 0;
    w->setLayout(l);
    return 1;
}

int lynx_qtLabelNew(const char* text, int parent) {
    ensureApp();
    QWidget* p = getAs<QWidget>(parent);
    QLabel* w = new QLabel(QString::fromUtf8(textOrEmpty(text).c_str()), p);
    return storeObj(w);
}

int lynx_qtLabelSetText(int handle, const char* text) {
    QLabel* w = getAs<QLabel>(handle);
    if (!w) return 0;
    w->setText(QString::fromUtf8(textOrEmpty(text).c_str()));
    return 1;
}

const char* lynx_qtLabelText(int handle) {
    QLabel* w = getAs<QLabel>(handle);
    if (!w) return stable("");
    return stable(w->text().toUtf8().constData());
}

int lynx_qtButtonNew(const char* text, int parent) {
    ensureApp();
    QWidget* p = getAs<QWidget>(parent);
    QPushButton* w = new QPushButton(QString::fromUtf8(textOrEmpty(text).c_str()), p);
    int handle = storeObj(w);
    if (handle > 0) {
        QObject::connect(w, &QPushButton::clicked, [handle]() {
            QtRec* rec = getRec(handle);
            if (rec) rec->clicked = true;
        });
    }
    return handle;
}

const char* lynx_qtButtonText(int handle) {
    QPushButton* w = getAs<QPushButton>(handle);
    if (!w) return stable("");
    return stable(w->text().toUtf8().constData());
}

int lynx_qtButtonWasClicked(int handle) {
    QtRec* rec = getRec(handle);
    if (!rec) return 0;
    bool v = rec->clicked;
    rec->clicked = false;
    return v ? 1 : 0;
}

int lynx_qtLineEditNew(int parent) {
    ensureApp();
    QWidget* p = getAs<QWidget>(parent);
    QLineEdit* w = new QLineEdit(p);
    return storeObj(w);
}

int lynx_qtLineEditSetText(int handle, const char* text) {
    QLineEdit* w = getAs<QLineEdit>(handle);
    if (!w) return 0;
    w->setText(QString::fromUtf8(textOrEmpty(text).c_str()));
    return 1;
}

const char* lynx_qtLineEditText(int handle) {
    QLineEdit* w = getAs<QLineEdit>(handle);
    if (!w) return stable("");
    return stable(w->text().toUtf8().constData());
}

int lynxer_module_init_v1(RegisterFunction function,
                                     RegisterConstant, RegisterType) {
    return function("qtAvailable", "lynx_qtAvailable", "cdecl:int64()") &&
           function("qtAppInit", "lynx_qtAppInit", "cdecl:int64()") &&
           function("qtProcessEvents", "lynx_qtProcessEvents", "cdecl:int64(int64)") &&
           function("qtAppQuit", "lynx_qtAppQuit", "cdecl:int64()") &&
           function("qtWidgetNew", "lynx_qtWidgetNew", "cdecl:int64()") &&
           function("qtWindowNew", "lynx_qtWindowNew", "cdecl:int64(cstring,int64,int64)") &&
           function("qtWidgetShow", "lynx_qtWidgetShow", "cdecl:int64(int64)") &&
           function("qtWidgetHide", "lynx_qtWidgetHide", "cdecl:int64(int64)") &&
           function("qtWidgetClose", "lynx_qtWidgetClose", "cdecl:int64(int64)") &&
           function("qtWidgetSetWindowTitle", "lynx_qtWidgetSetWindowTitle", "cdecl:int64(int64,cstring)") &&
           function("qtWidgetResize", "lynx_qtWidgetResize", "cdecl:int64(int64,int64,int64)") &&
           function("qtWidgetSetEnabled", "lynx_qtWidgetSetEnabled", "cdecl:int64(int64,int64)") &&
           function("qtVboxNew", "lynx_qtVboxNew", "cdecl:int64(int64)") &&
           function("qtLayoutAddWidget", "lynx_qtLayoutAddWidget", "cdecl:int64(int64,int64)") &&
           function("qtWidgetSetLayout", "lynx_qtWidgetSetLayout", "cdecl:int64(int64,int64)") &&
           function("qtLabelNew", "lynx_qtLabelNew", "cdecl:int64(cstring,int64)") &&
           function("qtLabelSetText", "lynx_qtLabelSetText", "cdecl:int64(int64,cstring)") &&
           function("qtLabelText", "lynx_qtLabelText", "cdecl:cstring(int64)") &&
           function("qtButtonNew", "lynx_qtButtonNew", "cdecl:int64(cstring,int64)") &&
           function("qtButtonText", "lynx_qtButtonText", "cdecl:cstring(int64)") &&
           function("qtButtonWasClicked", "lynx_qtButtonWasClicked", "cdecl:int64(int64)") &&
           function("qtLineEditNew", "lynx_qtLineEditNew", "cdecl:int64(int64)") &&
           function("qtLineEditSetText", "lynx_qtLineEditSetText", "cdecl:int64(int64,cstring)") &&
           function("qtLineEditText", "lynx_qtLineEditText", "cdecl:cstring(int64)")
               ? 0
               : 1;
}

} // extern "C"
