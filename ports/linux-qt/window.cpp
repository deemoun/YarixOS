#include "../qt/desktopmime.h"
#include "plugin.h"
#include <QImage>
#include <QSocketNotifier>
#include <QGuiApplication>
#include <QMimeData>
#include <QUrl>
#include <qpa/qplatformclipboard.h>
#include <QtFontDatabaseSupport/5.15.8/QtFontDatabaseSupport/private/qfreetypefontdatabase_p.h>
#include <QWindow>
#include <qpa/qplatformbackingstore.h>
#include <qpa/qplatformintegration.h>
#include <qpa/qplatformscreen.h>
#include <qpa/qplatformwindow.h>
#include <qpa/qwindowsysteminterface.h>
#include <private/qgenericunixeventdispatcher_p.h>
#include <errno.h>
#include <unistd.h>

namespace {
// The linuxrun display stream carries little-endian RGB32 scan lines.
// Writes can be partial, and signals must not break the next frame's alignment.
bool sendBytes(const void *data, size_t size) {
    const char *p = static_cast<const char *>(data);
    while (size) {
        ssize_t n = write(STDOUT_FILENO, p, qMin(size, size_t(4096)));
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return false;
        p += n;
        size -= n;
    }
    return true;
}

class Screen final : public QPlatformScreen {
public:
    QRect geometry() const override { return QRect(0, 0, 1024, 768); }
    int depth() const override { return 32; }
    QImage::Format format() const override { return QImage::Format_RGB32; }
};

class Store final : public QPlatformBackingStore {
    QImage frame;
public:
    using QPlatformBackingStore::QPlatformBackingStore;
    QPaintDevice *paintDevice() override { return &frame; }
    void resize(const QSize &size, const QRegion &) override {
        if (frame.size() == size) return;
        frame = QImage(size, QImage::Format_RGB32);
        frame.fill(Qt::white);
    }
    void flush(QWindow *target, const QRegion &, const QPoint &) override {
        if (target != window() || frame.isNull()) return;
        const quint32 header[] = {0x32525159u, quint32(frame.width()), quint32(frame.height())};
        if (!sendBytes(header, sizeof(header)) || !sendBytes(frame.constBits(), frame.sizeInBytes()))
            _exit(1);
    }
};

class Clipboard final : public QPlatformClipboard {
    QScopedPointer<QMimeData> current;
public:
    QMimeData *mimeData(QClipboard::Mode mode) override {
        return mode == QClipboard::Clipboard ? current.data() : nullptr;
    }
    void receive(const QByteArray &bytes, bool files) {
        current.reset(new QMimeData);
        DesktopMime::decode(*current,bytes,files);
        emitChanged(QClipboard::Clipboard);
    }
    void setMimeData(QMimeData *data, QClipboard::Mode mode) override {
        if (mode != QClipboard::Clipboard) { delete data; return; }
        current.reset(data);
        bool files;
        auto bytes = DesktopMime::encode(data,files);
        if (bytes.size() <= 4000) {
            const quint32 header[] = {0x31435159u, quint32(bytes.size()), quint32(files)};
            if (!sendBytes(header, sizeof(header)) || !sendBytes(bytes.constData(), bytes.size())) _exit(1);
        }
        emitChanged(mode);
    }
};

class Integration final : public QPlatformIntegration {
    Screen *screen = nullptr;
public:
    mutable QFreeTypeFontDatabase fonts;
    mutable Clipboard clip;
    mutable DesktopMime::FileDrag dragSource{[](const QByteArray &path) {
        const quint32 header[] = {0x31435159u, quint32(path.size()), 2};
        if (!sendBytes(header,sizeof(header)) || !sendBytes(path.constData(),path.size())) _exit(1);
    }};
    QPlatformDrag *drag() const override { return &dragSource; }
    QScopedPointer<QSocketNotifier> input;
    QByteArray pending;
    Qt::MouseButtons buttons;
    QPlatformFontDatabase *fontDatabase() const override { return &fonts; }
    QPlatformClipboard *clipboard() const override { return &clip; }
    void dispatch() {
        char buf[4096];
        auto count = read(0, buf, sizeof(buf));
        if (count < 0 && (errno == EINTR || errno == EAGAIN)) return;
        if (count <= 0) { input->setEnabled(false); return; }
        pending.append(buf, count);
        while (pending.size() >= 20) {
            quint32 e[5];
            memcpy(e, pending.constData(), sizeof(e));
            int length = e[0] >= 3 && e[0] <= 5 ? int(e[1]) : 0;
            if (length < 0 || length > 4096) _exit(1);
            if (pending.size() < 20 + length) return;
            auto payload = pending.mid(20, length);
            pending.remove(0, 20 + length);
            if (e[0] == 3 || e[0] == 5) { clip.receive(payload, e[0] == 5); continue; }
            auto w = QGuiApplication::focusWindow();
            if (!w) continue;
            auto mods = Qt::KeyboardModifiers(int(e[4] & 15) << 25);
            if (e[0] == 6) {
                QWindowSystemInterface::handleCloseEvent(w);
            } else if (e[0] == 7) {
                QPoint pos{int(e[1]), int(e[2])};
                QPoint delta{-int(e[3]),-int(e[4])};
                QWindowSystemInterface::handleWheelEvent(w,pos,w->mapToGlobal(pos),delta,delta*3);
            } else if (e[0] == 4) {
                QMimeData data;
                data.setUrls({QUrl::fromLocalFile(QString::fromUtf8(payload))});
                auto pos = w->geometry().center() - w->position();
                QWindowSystemInterface::handleDrag(w, &data, pos, Qt::CopyAction, Qt::LeftButton, Qt::NoModifier);
                QWindowSystemInterface::handleDrop(w, &data, pos, Qt::CopyAction, Qt::NoButton, Qt::NoModifier);
            } else if (e[0] == 1) {
                auto text = e[2] ? QString::fromUcs4(e+2, 1) : QString();
                QWindowSystemInterface::handleKeyEvent(w, e[3] ? QEvent::KeyPress : QEvent::KeyRelease,
                    int(e[1]), mods, text, e[3] == 2);
            } else {
                QPoint pos{int(e[1]), int(e[2])};
                auto button = Qt::MouseButton(e[3] & 7);
                bool down = e[3] & 8;
                buttons.setFlag(button, down);
                QWindowSystemInterface::handleMouseEvent(w, pos, w->mapToGlobal(pos), buttons, button,
                    !button ? QEvent::MouseMove : down ? QEvent::MouseButtonPress : QEvent::MouseButtonRelease, mods);
            }
        }
    }
    void initialize() override {
        input.reset(new QSocketNotifier(0, QSocketNotifier::Read));
        QObject::connect(input.data(), &QSocketNotifier::activated, [this]{ dispatch(); });
        screen = new Screen;
        QWindowSystemInterface::handleScreenAdded(screen, true);
    }
    ~Integration() override { if (screen) QWindowSystemInterface::handleScreenRemoved(screen); }
    QPlatformWindow *createPlatformWindow(QWindow *window) const override {
        QWindowSystemInterface::handleWindowActivated(window);
        return new QPlatformWindow(window);
    }
    QPlatformBackingStore *createPlatformBackingStore(QWindow *window) const override {
        return new Store(window);
    }
    QAbstractEventDispatcher *createEventDispatcher() const override { return createUnixEventDispatcher(); }
};
}

QPlatformIntegration *LinuxWindowPlugin::create(const QString &key, const QStringList &) {
    return key == QStringLiteral("yarix") ? new Integration : nullptr;
}

#ifdef __aarch64__
// Debian's static Qt font backend uses GCC's outlined atomic add ABI.
extern "C" __attribute__((visibility("hidden"))) int __aarch64_ldadd4_acq_rel(int value, int *ptr) {
    return __atomic_fetch_add(ptr, value, __ATOMIC_ACQ_REL);
}
#endif
