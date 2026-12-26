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

#define LYNX_EXPORT extern "C" __attribute__((visibility("default")))
extern "C" {

__attribute__((visibility("default"))) int qtshimAvailable(void) { return 1; }

__attribute__((visibility("default"))) int qtshimAppInit(void) {
    ensureApp();
    return g_app ? 1 : 0;
}

__attribute__((visibility("default"))) int qtshimProcessEvents(int maxMs) {
    ensureApp();
    if (!g_app) return 0;
    if (maxMs > 0) QCoreApplication::processEvents(QEventLoop::AllEvents, maxMs);
    else QCoreApplication::processEvents();
    return 1;
}

__attribute__((visibility("default"))) int qtshimAppQuit(void) {
    if (!g_app) return 0;
    QCoreApplication::quit();
    return 1;
}

__attribute__((visibility("default"))) int qtshimWidgetNew(void) {
    ensureApp();
    QWidget* w = new QWidget();
    return storeObj(w);
}

__attribute__((visibility("default"))) int qtshimWindowNew(const char* title, int width, int height) {
    ensureApp();
    QWidget* w = new QWidget();
    w->setWindowTitle(QString::fromUtf8(textOrEmpty(title).c_str()));
    if (width > 0 && height > 0) w->resize(width, height);
    return storeObj(w);
}

__attribute__((visibility("default"))) int qtshimWidgetShow(int handle) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->show();
    return 1;
}

__attribute__((visibility("default"))) int qtshimWidgetHide(int handle) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->hide();
    return 1;
}

__attribute__((visibility("default"))) int qtshimWidgetClose(int handle) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->close();
    return 1;
}

__attribute__((visibility("default"))) int qtshimWidgetSetWindowTitle(int handle, const char* title) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->setWindowTitle(QString::fromUtf8(textOrEmpty(title).c_str()));
    return 1;
}

__attribute__((visibility("default"))) int qtshimWidgetResize(int handle, int width, int height) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->resize(width, height);
    return 1;
}

__attribute__((visibility("default"))) int qtshimWidgetSetEnabled(int handle, int enabled) {
    QWidget* w = getAs<QWidget>(handle);
    if (!w) return 0;
    w->setEnabled(enabled != 0);
    return 1;
}

__attribute__((visibility("default"))) int qtshimVboxNew(int parent) {
    ensureApp();
    QWidget* p = getAs<QWidget>(parent);
    QVBoxLayout* layout = new QVBoxLayout(p);
    return storeObj(layout);
}

__attribute__((visibility("default"))) int qtshimLayoutAddWidget(int layoutHandle, int widgetHandle) {
    QBoxLayout* layout = getAs<QBoxLayout>(layoutHandle);
    QWidget* w = getAs<QWidget>(widgetHandle);
    if (!layout || !w) return 0;
    layout->addWidget(w);
    return 1;
}

__attribute__((visibility("default"))) int qtshimWidgetSetLayout(int widgetHandle, int layoutHandle) {
    QWidget* w = getAs<QWidget>(widgetHandle);
    QLayout* l = getAs<QLayout>(layoutHandle);
    if (!w || !l) return 0;
    w->setLayout(l);
    return 1;
}

__attribute__((visibility("default"))) int qtshimLabelNew(const char* text, int parent) {
    ensureApp();
    QWidget* p = getAs<QWidget>(parent);
    QLabel* w = new QLabel(QString::fromUtf8(textOrEmpty(text).c_str()), p);
    return storeObj(w);
}

__attribute__((visibility("default"))) int qtshimLabelSetText(int handle, const char* text) {
    QLabel* w = getAs<QLabel>(handle);
    if (!w) return 0;
    w->setText(QString::fromUtf8(textOrEmpty(text).c_str()));
    return 1;
}

__attribute__((visibility("default"))) const char* qtshimLabelText(int handle) {
    QLabel* w = getAs<QLabel>(handle);
    if (!w) return stable("");
    return stable(w->text().toUtf8().constData());
}

__attribute__((visibility("default"))) int qtshimButtonNew(const char* text, int parent) {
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

__attribute__((visibility("default"))) const char* qtshimButtonText(int handle) {
    QPushButton* w = getAs<QPushButton>(handle);
    if (!w) return stable("");
    return stable(w->text().toUtf8().constData());
}

__attribute__((visibility("default"))) int qtshimButtonWasClicked(int handle) {
    QtRec* rec = getRec(handle);
    if (!rec) return 0;
    bool v = rec->clicked;
    rec->clicked = false;
    return v ? 1 : 0;
}

__attribute__((visibility("default"))) int qtshimLineEditNew(int parent) {
    ensureApp();
    QWidget* p = getAs<QWidget>(parent);
    QLineEdit* w = new QLineEdit(p);
    return storeObj(w);
}

__attribute__((visibility("default"))) int qtshimLineEditSetText(int handle, const char* text) {
    QLineEdit* w = getAs<QLineEdit>(handle);
    if (!w) return 0;
    w->setText(QString::fromUtf8(textOrEmpty(text).c_str()));
    return 1;
}

__attribute__((visibility("default"))) const char* qtshimLineEditText(int handle) {
    QLineEdit* w = getAs<QLineEdit>(handle);
    if (!w) return stable("");
    return stable(w->text().toUtf8().constData());
}



} // extern "C"


extern "C" void* lynx_qt_force_link_all[] = {
    (void*)qtshimAvailable,
    (void*)qtshimAppInit,
    (void*)qtshimProcessEvents,
    (void*)qtshimAppQuit,
    (void*)qtshimWidgetNew,
    (void*)qtshimWindowNew,
    (void*)qtshimWidgetShow,
    (void*)qtshimWidgetHide,
    (void*)qtshimWidgetClose,
    (void*)qtshimWidgetSetWindowTitle,
    (void*)qtshimWidgetResize,
    (void*)qtshimWidgetSetEnabled,
    (void*)qtshimVboxNew,
    (void*)qtshimLayoutAddWidget,
    (void*)qtshimWidgetSetLayout,
    (void*)qtshimLabelNew,
    (void*)qtshimLabelSetText,
    (void*)qtshimLabelText,
    (void*)qtshimButtonNew,
    (void*)qtshimButtonText,
    (void*)qtshimButtonWasClicked,
    (void*)qtshimLineEditNew,
    (void*)qtshimLineEditSetText,
    (void*)qtshimLineEditText,
};
