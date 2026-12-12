#pragma once
#include <QBuffer>
#include <QDrag>
#include <QEventLoop>
#include <QGuiApplication>
#include <QImage>
#include <QKeyEvent>
#include <QMimeData>
#include <QMouseEvent>
#include <QUrl>
#include <qpa/qplatformdrag.h>

// Both Qt plugins use the compositor's UTF-8 clipboard and NUL-separated file list.
namespace DesktopMime {
inline QByteArray encode(const QMimeData *data, bool &files) {
    files = false;
    if (!data) return {};
    if (data->hasUrls()) {
        QByteArray paths;
        for (const auto &url : data->urls()) {
            auto path = url.toLocalFile().toUtf8();
            if (!path.startsWith('/') || path.contains('\0')) return data->text().toUtf8();
            if (!paths.isEmpty()) paths += '\0';
            paths += path;
        }
        if (!paths.isEmpty()) { files = true; return paths; }
    }
    if (data->hasImage()) {
        auto image = qvariant_cast<QImage>(data->imageData());
        if (!image.isNull() && image.width() <= 512 && image.height() <= 512) {
            QBuffer png;
            png.open(QIODevice::WriteOnly);
            if (image.save(&png, "PNG"))
                return QByteArray("data:image/png;base64,") + png.data().toBase64();
        }
    }
    return data->text().toUtf8();
}

inline void decode(QMimeData &data, const QByteArray &bytes, bool files) {
    if (files) {
        QList<QUrl> urls;
        for (const auto &path : bytes.split('\0'))
            if (path.startsWith('/')) urls.append(QUrl::fromLocalFile(QString::fromUtf8(path)));
        data.setUrls(urls);
        return;
    }
    data.setText(QString::fromUtf8(bytes));
    if (bytes.startsWith("data:image/png;base64,")) {
        const auto png = QByteArray::fromBase64(bytes.mid(22));
        if (png.size() < 24 || !png.startsWith("\x89PNG\r\n\x1a\n")) return;
        auto dimension = [&](int i) {
            return png[i] == 0 && png[i+1] == 0 && (uchar(png[i+2])*256 + uchar(png[i+3])) <= 512;
        };
        if (dimension(16) && dimension(20)) {
            auto image = QImage::fromData(png,"PNG");
            if (!image.isNull()) data.setImageData(image);
        }
    }
}

// A drop is a copy-only offer. The compositor decides whether the release
// actually crossed into another client. Never authorize source removal.
class FileDrag final : public QObject, public QPlatformDrag {
    void (*offer)(const QByteArray &);
    QEventLoop *active = nullptr;
    bool eventFilter(QObject *, QEvent *e) override {
        if (!active) return false;
        if (e->type() == QEvent::MouseButtonRelease &&
            static_cast<QMouseEvent *>(e)->button() == Qt::LeftButton) active->exit(1);
        if (e->type() == QEvent::KeyPress && static_cast<QKeyEvent *>(e)->key() == Qt::Key_Escape)
            cancelDrag();
        return false;
    }
public:
    explicit FileDrag(void (*send)(const QByteArray &)) : offer(send) {}
    void cancelDrag() override { if (active) active->exit(0); }
    Qt::DropAction drag(QDrag *source) override {
        if (active || !source->mimeData() || !(source->supportedActions() & Qt::CopyAction) ||
            !(QGuiApplication::mouseButtons() & Qt::LeftButton)) return Qt::IgnoreAction;
        bool files;
        const auto path = encode(source->mimeData(),files);
        if (!files || path.contains('\0') || path.size()>4096) return Qt::IgnoreAction;
        QEventLoop loop;
        active = &loop;
        qGuiApp->installEventFilter(this);
        int released = loop.exec();
        qGuiApp->removeEventFilter(this);
        active = nullptr;
        if (released == 1) offer(path);
        return Qt::IgnoreAction;
    }
};
}
