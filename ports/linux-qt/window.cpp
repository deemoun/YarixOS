#include "plugin.h"
#include <QImage>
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
        const quint32 header[] = {0x31525159u, quint32(frame.width()), quint32(frame.height())};
        if (!sendBytes(header, sizeof(header)) || !sendBytes(frame.constBits(), frame.sizeInBytes()))
            _exit(1);
    }
};

class Integration final : public QPlatformIntegration {
    Screen *screen = nullptr;
public:
    void initialize() override {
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
