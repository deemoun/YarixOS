#pragma once

#include <QByteArray>
#include <QImage>
#include <QString>
#include <yarix/window.h>

// Owns one compositor surface. The toolkit event dispatcher must drain events
// and retry a pending frame after YARIX_FRAME. Always repaint after YARIX_RESIZE.
class YarixRasterWindow final {
public:
    explicit YarixRasterWindow(const QString &title, const QSize &initialSize)
        : window(yarix_window_open(title.toUtf8().constData(),
                                   initialSize.width(), initialSize.height())) {}
    ~YarixRasterWindow() { yarix_window_close(window); }
    YarixRasterWindow(const YarixRasterWindow &) = delete;
    YarixRasterWindow &operator=(const YarixRasterWindow &) = delete;

    bool isOpen() const { return window != nullptr; }

    int nextEvent(YarixEvent &event, bool wait) {
        return yarix_window_event(window, &event, wait);
    }

    int present(const QImage &backingStore) {
        if (backingStore.format() != QImage::Format_ARGB32_Premultiplied &&
            backingStore.format() != QImage::Format_RGB32)
            return -1;
        return yarix_window_present(window,
            reinterpret_cast<const uint32_t *>(backingStore.constBits()),
            backingStore.width(), backingStore.height(),
            backingStore.bytesPerLine() / sizeof(uint32_t));
    }

private:
    YarixWindow *window;
};
