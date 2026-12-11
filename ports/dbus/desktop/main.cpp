#include <QApplication>
#include <QDBusConnection>
#include <QDBusContext>
#include <QDBusMessage>
#include <QDBusObjectPath>
#include <QDialog>
#include <QFileInfo>
#include <QHash>
#include <QLabel>
#include <QProcess>
#include <QPushButton>
#include <QRegularExpression>
#include <QTimer>
#include <QUrl>
#include <QVBoxLayout>
#include <QVariantMap>

static constexpr auto desktopPath = "/org/freedesktop/portal/desktop";
static constexpr auto requestInterface = "org.freedesktop.portal.Request";

class FileManager : public QObject, protected QDBusContext {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.freedesktop.FileManager1")
    void show(const QStringList &uris, bool folders) {
        QStringList paths;
        for (const QString &uri : uris) {
            QUrl url(uri, QUrl::StrictMode);
            QString path = url.toLocalFile();
            if (!url.isValid() || !url.host().isEmpty() || !path.startsWith('/') ||
                path.contains(QChar::Null) || !QFileInfo::exists(path) ||
                (folders && !QFileInfo(path).isDir())) {
                sendErrorReply(QDBusError::InvalidArgs, "Expected an existing local file URI");
                return;
            }
            paths.append(path);
        }
        for (const QString &path : paths) {
            auto child = new QProcess(this);
            connect(child, &QProcess::finished, child, &QObject::deleteLater);
            child->start("/bin/files", {path});
            if (!child->waitForStarted()) {
                sendErrorReply(QDBusError::Failed, child->errorString());
                child->deleteLater();
                return;
            }
        }
    }
public slots:
    void ShowItems(const QStringList &uris, const QString &) { show(uris, false); }
    void ShowFolders(const QStringList &uris, const QString &) { show(uris, true); }
};

class Request : public QObject, protected QDBusContext {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.freedesktop.portal.Request")
public:
    QString owner, path;
    explicit Request(QObject *parent) : QObject(parent) {}
    void finish(uint status) {
        if (path.isEmpty()) return;
        auto bus = QDBusConnection::sessionBus();
        auto signal = QDBusMessage::createTargetedSignal(owner, path, requestInterface, "Response");
        signal << status << QVariantMap{};
        bus.send(signal);
        dispose();
    }
    void dispose() {
        QDBusConnection::sessionBus().unregisterObject(path);
        path.clear();
        deleteLater();
    }
public slots:
    void Close() {
        if (message().service() != owner) {
            sendErrorReply(QDBusError::AccessDenied, "Request belongs to another caller");
            return;
        }
        dispose();
    }
};

class Portal : public QObject, protected QDBusContext {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.freedesktop.portal.OpenURI")
    Q_PROPERTY(uint version READ version CONSTANT)
    quint64 serial = 0;
public:
    uint version() const { return 1; }
public slots:
    QDBusObjectPath OpenURI(const QString &, const QString &uri, const QVariantMap &options) {
        QUrl url(uri, QUrl::StrictMode);
        if (!url.isValid() || url.host().isEmpty() || (url.scheme() != "http" && url.scheme() != "https")) {
            sendErrorReply(QDBusError::NotSupported, "Supported URI schemes are http and https");
            return {};
        }
        QString token = options.value("handle_token", QString("yarix%1").arg(++serial)).toString();
        static const QRegularExpression valid("^[A-Za-z0-9_]{1,255}$");
        if (!valid.match(token).hasMatch() || options.value("ask").toBool() || options.value("writable").toBool()) {
            sendErrorReply(QDBusError::InvalidArgs, "Unsupported option or invalid handle token");
            return {};
        }
        auto req = new Request(this);
        req->owner = message().service();
        req->path = QString(desktopPath) + "/request/" + req->owner.mid(1).replace('.', '_') + "/" + token;
        if (!connection().registerObject(req->path, req, QDBusConnection::ExportAllSlots)) {
            delete req;
            sendErrorReply(QDBusError::Failed, "Request path already in use");
            return {};
        }
        QTimer::singleShot(0, req, [req,url] {
            if (req->path.isEmpty()) return;
            auto child = new QProcess(req);
            QObject::connect(child, &QProcess::finished, req, [req](int code, QProcess::ExitStatus status) {
                req->finish(code == 0 && status == QProcess::NormalExit ? 0 : 2);
            });
            QObject::connect(child, &QProcess::errorOccurred, req, [req](QProcess::ProcessError e) {
                if (e == QProcess::FailedToStart) req->finish(2);
            });
            child->start("/bin/open", {"--", QString::fromLatin1(url.toEncoded())});
        });
        return QDBusObjectPath(req->path);
    }
};

class Notifications : public QObject, protected QDBusContext {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.freedesktop.Notifications")
    struct Item { QString owner; QDialog *dialog = nullptr; };
    QHash<uint,Item> items;
    uint next = 0;
    void finish(uint id, uint reason) {
        if (!items.contains(id)) return;
        auto item = items.take(id);
        item.dialog->hide();
        item.dialog->deleteLater();
        emit NotificationClosed(id,reason);
    }
signals:
    void NotificationClosed(uint id, uint reason);
    void ActionInvoked(uint id, const QString &key);
public slots:
    QStringList GetCapabilities() { return {"actions","body"}; }
    QString GetServerInformation(QString &vendor, QString &version, QString &spec) {
        vendor = "YarixOS"; version = "1"; spec = "1.2"; return "YarixOS";
    }
    uint Notify(const QString &app, uint replaces, const QString &, const QString &summary,
                const QString &body, const QStringList &actions, const QVariantMap &, int timeout) {
        const auto owner = message().service();
        if (items.contains(replaces) && items.value(replaces).owner != owner) {
            sendErrorReply(QDBusError::AccessDenied,"Notification belongs to another caller"); return 0;
        }
        if (actions.size() % 2 || actions.size() > 32 || (items.size() >= 64 && !items.contains(replaces))) {
            sendErrorReply(QDBusError::LimitsExceeded,"Notification limit exceeded"); return 0;
        }
        uint id = replaces;
        if (items.contains(id)) {
            auto previous = items.take(id).dialog;
            previous->hide();
            previous->deleteLater();
        }
        else { do { id = ++next; } while (!id || items.contains(id)); }
        auto dialog = new QDialog;
        items.insert(id, {owner,dialog});
        dialog->setWindowTitle(app.isEmpty() ? "Notification" : app.left(128));
        auto layout = new QVBoxLayout(dialog);
        for (const auto &text : {summary,body}) {
            auto label = new QLabel(dialog);
            label->setTextFormat(Qt::PlainText); label->setWordWrap(true);
            label->setText(text.left(4096)); layout->addWidget(label);
        }
        for (int i=0; i<actions.size(); i+=2) {
            auto button = new QPushButton(actions[i+1],dialog);
            layout->addWidget(button);
            connect(button,&QPushButton::clicked,dialog,[this,id,dialog,key=actions[i]] {
                if (items.value(id).dialog != dialog) return;
                emit ActionInvoked(id,key); finish(id,2);
            });
        }
        connect(dialog,&QDialog::rejected,this,[this,id,dialog]{ if (items.value(id).dialog == dialog) finish(id,2); });
        if (timeout != 0) QTimer::singleShot(timeout < 0 ? 5000 : timeout,dialog,[this,id,dialog] {
            if (items.value(id).dialog == dialog) finish(id,1);
        });
        dialog->show();
        return id;
    }
    void CloseNotification(uint id) {
        if (!items.contains(id)) {sendErrorReply(QDBusError::InvalidArgs,"Unknown notification");return;}
        if (items.value(id).owner != message().service()) {sendErrorReply(QDBusError::AccessDenied,"Notification belongs to another caller");return;}
        finish(id,3);
    }
};

int main(int argc,char **argv) {
    QApplication app(argc,argv);
    app.setQuitOnLastWindowClosed(false);
    FileManager files;
    Portal portal;
    Notifications notifications;
    auto bus=QDBusConnection::sessionBus();
    auto flags=QDBusConnection::ExportAllSlots|QDBusConnection::ExportAllProperties|QDBusConnection::ExportAllSignals;
    if (!bus.registerObject("/org/freedesktop/FileManager1",&files,flags) ||
        !bus.registerObject(desktopPath,&portal,flags) ||
        !bus.registerObject("/org/freedesktop/Notifications",&notifications,flags) ||
        !bus.registerService("org.freedesktop.FileManager1") ||
        !bus.registerService("org.freedesktop.portal.Desktop") ||
        !bus.registerService("org.freedesktop.Notifications")) return 1;
    return app.exec();
}
#include "main.moc"
