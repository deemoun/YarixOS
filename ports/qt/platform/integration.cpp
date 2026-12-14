#include <QGuiApplication>
#include <QImage>
#include <QMimeData>
#include <QUrl>
#include <qpa/qplatformclipboard.h>
#include "../desktopmime.h"
#include <QPainter>
#include <QPalette>
#include <QVariant>
#include <QSocketNotifier>
#include <QWindow>
#include <QtGui/private/qfreetypefontdatabase_p.h>
#include <QtGui/private/qgenericunixeventdispatcher_p.h>
#include <qpa/qplatformbackingstore.h>
#include <qpa/qplatformintegrationplugin.h>
#include <qpa/qplatformintegration.h>
#include <qpa/qplatformscreen.h>
#include <qpa/qplatformwindow.h>
#include <qpa/qwindowsysteminterface.h>
#include <yarix/window.h>
#include <unistd.h>
#include <memory>

namespace {
using Events = QWindowSystemInterface;

// QPA also serves plain QGuiApplication clients. Use the QApplication property
// when present so the platform plugin has no link dependency on QtWidgets.
void applyAppearance(int theme) {
    static int current = -1;
    if (current == theme) return;
    static const QPalette original = QGuiApplication::palette();
    static const QVariant sheet = qGuiApp->property("styleSheet");
    const bool classic = theme == YARIX_CLASSIC;
    const bool dark = theme == YARIX_DARK;
    if (current == YARIX_CLASSIC && sheet.isValid())
        qGuiApp->setProperty("styleSheet", sheet);
    current = theme;
    QPalette palette = original;
    if (classic || dark) {
        const QColor face(dark ? 0x192836 : 0xd4d0c8);
        const QColor ink(dark ? 0xe5edf2 : 0x000000);
        for (auto role : {QPalette::Window, QPalette::Button})
            palette.setColor(role, face);
        for (auto role : {QPalette::WindowText, QPalette::ButtonText, QPalette::Text}) {
            palette.setColor(role, ink);
            palette.setColor(QPalette::Disabled, role, QColor(dark ? 0x8999a6 : 0x707070));
        }
        palette.setColor(QPalette::Base, QColor(dark ? 0x101a24 : 0xffffff));
        palette.setColor(QPalette::AlternateBase, face);
        palette.setColor(QPalette::Highlight, QColor(dark ? 0x35afae : 0x0a246a));
        palette.setColor(QPalette::HighlightedText, dark ? Qt::black : Qt::white);
        palette.setColor(QPalette::Light, QColor(dark ? 0x435669 : 0xffffff));
        palette.setColor(QPalette::Dark, QColor(dark ? 0x0b141c : 0x595959));
        palette.setColor(QPalette::Mid, QColor(dark ? 0x354759 : 0x99978f));
    }
    QGuiApplication::setPalette(palette);
    if (classic && sheet.isValid()) {
        const auto rules = QStringLiteral(R"(
            QMenuBar, QMenu, QToolBar, QStatusBar { background: #d4d0c8; color: black; }
            QMenu { border: 1px outset white; padding: 2px; }
            QMenuBar::item, QMenu::item { background: transparent; }
            QMenuBar::item:selected, QMenu::item:selected { background: #0a246a; color: white; }
            QMenu::item:disabled, QPushButton:disabled, QToolButton:disabled { color: #707070; }
            QMenu::separator { height: 1px; background: #99978f; margin: 3px; }
            QPushButton, QToolButton, QHeaderView::section {
                background: #d4d0c8; color: black; border-radius: 0;
                border: 1px solid white; border-right-color: #595959;
                border-bottom-color: #595959; padding: 3px;
            }
            QPushButton:hover, QToolButton:hover { background: #e4e1da; }
            QPushButton:pressed, QToolButton:pressed, QToolButton:checked {
                background: #bab7af; border-color: #595959 white white #595959;
            }
        )");
        qGuiApp->setProperty("styleSheet", QString(sheet.toString() + rules));
    }
}

class Screen final : public QPlatformScreen {
public:
    QRect area;
    QRect geometry() const override { return area; }
    int depth() const override { return 32; }
    QImage::Format format() const override { return QImage::Format_ARGB32_Premultiplied; }
};

Qt::KeyboardModifiers modifiers(unsigned bits) {
    Qt::KeyboardModifiers result;
    if (bits & 1) result |= Qt::ShiftModifier;
    if (bits & 2) result |= Qt::ControlModifier;
    if (bits & 4) result |= Qt::AltModifier;
    if (bits & 8) result |= Qt::MetaModifier;
    if (bits & 16) result |= Qt::GroupSwitchModifier;
    return result;
}

class Clipboard final : public QPlatformClipboard {
    std::unique_ptr<QMimeData> data;
public:
    YarixWindow *focused = nullptr;
    QMimeData *mimeData(QClipboard::Mode mode) override {
        return mode == QClipboard::Clipboard ? data.get() : nullptr;
    }
    void receive(const QByteArray &bytes,bool files) {
        data = std::make_unique<QMimeData>();
        DesktopMime::decode(*data,bytes,files);
        emitChanged(QClipboard::Clipboard);
    }
    void setMimeData(QMimeData *value, QClipboard::Mode mode) override {
        if (mode != QClipboard::Clipboard) { delete value; return; }
        data.reset(value);
        bool files;
        const auto bytes = DesktopMime::encode(value,files);
        if (focused && bytes.size() <= 4000)
            yarix_window_copy(focused, bytes.constData(), bytes.size(),files);
        emitChanged(mode);
    }
};

Clipboard &desktopClipboard() {
    static Clipboard clipboard;
    return clipboard;
}

class Window final : public QPlatformWindow {
public:
    explicit Window(QWindow *w) : QPlatformWindow(w) {}
    ~Window() override { release(); }

    void setVisible(bool visible) override {
        if (!visible) {
            release();
            Events::handleExposeEvent(window(), {});
            return;
        }
        if (surface || owner) return;
        if (window()->type() == Qt::Popup || window()->type() == Qt::ToolTip) {
            QWindow *parent = window()->transientParent();
            if (!parent) parent = QGuiApplication::focusWindow();
            if (parent && parent != window() && parent->handle()) {
                auto *platform = static_cast<Window *>(parent->handle());
                owner = platform->owner ? platform->owner : platform;
                owner->popups.append(this);
                setGeometry(geometry());
                Events::handleExposeEvent(window(), QRect(QPoint(), geometry().size()));
                return;
            }
        }
        QSize size = window()->size().expandedTo(QSize(1, 1));
        surface = yarix_window_open(window()->title().toUtf8().constData(), size.width(), size.height());
        if (!surface) { Events::handleCloseEvent(window()); return; }
        yarix_window_watch_theme(surface);
        fd = yarix_window_event_fd(surface);
        if (fd < 0) { release(); Events::handleCloseEvent(window()); return; }
        notifier = std::make_unique<QSocketNotifier>(fd, QSocketNotifier::Read);
        QObject::connect(notifier.get(), &QSocketNotifier::activated, notifier.get(), [this] { drain(); });
        drain();
        Events::handleExposeEvent(window(), QRect(QPoint(), size));
    }

    void setGeometry(const QRect &requested) override {
        QRect rect = requested;
        if (owner) {
            const QRect area = owner->geometry();
            rect.moveLeft(qBound(area.left(), rect.left(), qMax(area.left(), area.right() - rect.width() + 1)));
            rect.moveTop(qBound(area.top(), rect.top(), qMax(area.top(), area.bottom() - rect.height() + 1)));
        }
        QPlatformWindow::setGeometry(rect);
        if (owner) {
            if (rect != requested) Events::handleGeometryChange(window(), rect);
            owner->repaint();
        }
    }

    void flush(const QImage &image) {
        content = image;
        (owner ? owner : this)->repaint();
    }

private:
    YarixWindow *surface = nullptr;
    Window *owner = nullptr;
    QList<Window *> popups;
    int fd = -1;
    std::unique_ptr<QSocketNotifier> notifier;
    Qt::MouseButtons buttons;
    QImage content;
    bool dirty = false;

    void release() {
        if (owner) {
            Window *parent = owner;
            owner = nullptr;
            parent->popups.removeOne(this);
            parent->repaint();
        }
        for (Window *popup : popups) popup->owner = nullptr;
        popups.clear();
        notifier.reset();
        if (fd >= 0) ::close(fd);
        fd = -1;
        if (desktopClipboard().focused == surface) desktopClipboard().focused = nullptr;
        yarix_window_close(surface);
        surface = nullptr;
        buttons = {};
        content = {};
        dirty = false;
    }
    void repaint() {
        dirty = true;
        present();
    }
    void present() {
        if (!surface || !dirty || content.isNull()) return;
        QImage frame = content;
        if (!popups.isEmpty()) {
            QPainter painter(&frame);
            for (Window *popup : popups)
                painter.drawImage(popup->geometry().topLeft() - geometry().topLeft(), popup->content);
        }
        int result = yarix_window_present(surface, reinterpret_cast<const uint32_t *>(frame.constBits()),
            frame.width(), frame.height(), frame.bytesPerLine() / 4);
        if (result != 0) dirty = false;
    }
    void drain() {
        YarixEvent e;
        int result;
        while ((result = yarix_window_event(surface, &e, 0)) > 0) {
            QPoint pos(e.x, e.y);
            QPoint global = pos + geometry().topLeft();
            switch (e.kind) {
            case YARIX_THEME: applyAppearance(e.a); break;
            case YARIX_FRAME: present(); break;
            case YARIX_RESIZE: {
                QRect rect(geometry().topLeft(), QSize(e.x, e.y));
                QPlatformWindow::setGeometry(rect);
                Events::handleGeometryChange(window(), rect);
                Events::handleExposeEvent(window(), QRect(QPoint(), rect.size()));
                break;
            }
            case YARIX_FOCUS:
                if (e.a) {
                    desktopClipboard().focused = surface;
                    yarix_window_request_clipboard(surface);
                } else {
                    // Each window drains a separate queue. A late focus loss
                    // from the parent must not deactivate its new dialog.
                    if (desktopClipboard().focused != surface) break;
                    desktopClipboard().focused = nullptr;
                }
                Events::handleFocusWindowChanged(e.a ? window() : nullptr);
                break;
            case YARIX_FILES:
            case YARIX_CLIPBOARD:
                if (desktopClipboard().focused == surface)
                    desktopClipboard().receive(QByteArray(yarix_window_payload(surface), e.a),e.kind == YARIX_FILES);
                break;
            case YARIX_DROP: {
                QMimeData data;
                data.setUrls({QUrl::fromLocalFile(QString::fromUtf8(yarix_window_payload(surface), e.a))});
                QPoint point = window()->mapFromGlobal(QCursor::pos());
                if (!QRect(QPoint(),window()->size()).contains(point)) point = QRect(QPoint(),window()->size()).center();
                Events::handleDrag(window(), &data, point, Qt::CopyAction, Qt::LeftButton, Qt::NoModifier);
                Events::handleDrop(window(), &data, point, Qt::CopyAction, Qt::NoButton, Qt::NoModifier);
                break;
            }
            case YARIX_CLOSE: Events::handleCloseEvent(window()); break;
            case YARIX_LEAVE: Events::handleLeaveEvent(window()); break;
            case YARIX_MOTION:
                Events::handleMouseEvent(window(), pos, global, buttons, Qt::NoButton, QEvent::MouseMove, modifiers(e.mods));
                break;
            case YARIX_BUTTON: {
                if (e.a < 0 || e.a > 4) break;
                auto button = static_cast<Qt::MouseButton>(1 << e.a);
                buttons.setFlag(button, e.b != 0);
                Events::handleMouseEvent(window(), pos, global, buttons, button,
                    e.b ? QEvent::MouseButtonPress : QEvent::MouseButtonRelease, modifiers(e.mods));
                break;
            }
            case YARIX_SCROLL: Events::handleWheelEvent(window(), pos, global, QPoint(e.a, e.b), {}); break;
            case YARIX_KEY: {
                char32_t codepoint = e.text;
                QString text = codepoint ? QString::fromUcs4(&codepoint, 1) : QString();
                int key = e.a >= 'a' && e.a <= 'z' ? e.a - 'a' + 'A' : e.a;
                Events::handleKeyEvent(window(), e.b ? QEvent::KeyPress : QEvent::KeyRelease,
                    key, modifiers(e.mods), text, e.b == 2);
                break;
            }
            }
        }
        if (result < 0) {
            notifier->setEnabled(false);
            Events::handleCloseEvent(window());
        }
    }
};

class BackingStore final : public QPlatformBackingStore {
    QImage pixels;
public:
    using QPlatformBackingStore::QPlatformBackingStore;
    QPaintDevice *paintDevice() override { return &pixels; }
    void resize(const QSize &size, const QRegion &) override {
        if (pixels.size() == size) return;
        pixels = QImage(size, QImage::Format_ARGB32_Premultiplied);
        pixels.fill(Qt::transparent);
    }
    void flush(QWindow *target, const QRegion &, const QPoint &) override {
        if (target == window() && target->handle())
            static_cast<Window *>(target->handle())->flush(pixels);
    }
};

class Fonts final : public QFreeTypeFontDatabase {
public:
    QString fontDir() const override { return QStringLiteral("/fonts"); }
};

class Integration final : public QPlatformIntegration {
    Screen *screen = nullptr;
    mutable Fonts fonts;
    mutable DesktopMime::FileDrag dragSource{[](const QByteArray &path) {
        if (auto surface=desktopClipboard().focused) yarix_window_copy(surface,path.constData(),path.size(),2);
    }};
    QPlatformDrag *drag() const override { return &dragSource; }
public:
    void initialize() override {
        int w, h;
        if (yarix_screen_size(&w, &h) < 0) qFatal("Cannot connect to the YarixOS compositor");
        screen = new Screen;
        screen->area = QRect(0, 0, w, h);
        Events::handleScreenAdded(screen, true);
    }
    ~Integration() override { if (screen) Events::handleScreenRemoved(screen); }
    QPlatformClipboard *clipboard() const override { return &desktopClipboard(); }
    QPlatformFontDatabase *fontDatabase() const override { return &fonts; }
    QPlatformWindow *createPlatformWindow(QWindow *window) const override { return new Window(window); }
    QPlatformBackingStore *createPlatformBackingStore(QWindow *window) const override { return new BackingStore(window); }
    QAbstractEventDispatcher *createEventDispatcher() const override { return createUnixEventDispatcher(); }
};
}

class QYarixIntegrationPlugin final : public QPlatformIntegrationPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QPlatformIntegrationFactoryInterface_iid FILE "yarix.json")
public:
    QPlatformIntegration *create(const QString &key, const QStringList &) override {
        return key.compare(QStringLiteral("yarix"), Qt::CaseInsensitive) == 0 ? new Integration : nullptr;
    }
};
#include "integration.moc"
