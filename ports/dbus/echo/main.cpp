#include <QCoreApplication>
#include <QDBusConnection>
#include <QDBusError>
#include <QDBusMessage>
#include <QDBusVirtualObject>
#include <QTimer>
#include <QFile>
#include <QDBusUnixFileDescriptor>
#include <unistd.h>
#include <QDBusObjectPath>
#include <QDBusArgument>
#include <QVariantMap>
#include <cstdio>

class Echo final : public QDBusVirtualObject {
public:
    QString introspect(const QString &) const override {
        return QStringLiteral("<interface name=\"org.yarixos.Echo\"><method name=\"Echo\"><arg direction=\"in\" type=\"s\"/><arg direction=\"out\" type=\"s\"/></method></interface>");
    }

    bool handleMessage(const QDBusMessage &message, const QDBusConnection &bus) override {
        if (message.interface() == "org.yarixos.Echo" && message.member() == "ReadFile" && message.signature() == "h") {
            auto file = message.arguments().first().value<QDBusUnixFileDescriptor>();
            char bytes[32];
            auto n = read(file.fileDescriptor(), bytes, sizeof(bytes));
            return bus.send(message.createReply(n < 0 ? QString("read failed") : QString::fromUtf8(bytes,n)));
        }
        if (message.interface() != QStringLiteral("org.yarixos.Echo") ||
            message.member() != QStringLiteral("Echo") || message.signature() != QStringLiteral("s"))
            return false;
        return bus.send(message.createReply(QStringLiteral("Qt received: ") +
                                            message.arguments().front().toString()));
    }
};

class DesktopCheck : public QObject {
    Q_OBJECT
public:
    uint expected = 0;
    QString expectedUri;
public slots:
    void response(uint status, const QVariantMap &results) {
        printf("portal response %u\n", status);
        bool matches = status == expected;
        if (matches && !expectedUri.isEmpty()) {
            const auto uris = results.value("uris");
            matches = qdbus_cast<QStringList>(uris) == QStringList{expectedUri};
        }
        QCoreApplication::exit(matches ? 0 : 1);
    }
};

static int checkDesktop(QCoreApplication &app, QDBusConnection &bus, bool picker, bool save = false) {
    auto invoke = [&](QString name, QString path, QString interface, QString member, QVariantList args) {
        auto msg = QDBusMessage::createMethodCall(name, path, interface, member);
        msg.setArguments(args);
        auto reply = bus.call(msg, QDBus::Block, 5000);
        if (reply.type() == QDBusMessage::ErrorMessage)
            fprintf(stderr, "%s: %s\n", qPrintable(member), qPrintable(reply.errorMessage()));
        return reply;
    };
    QString service = "org.freedesktop.Notifications", path = "/org/freedesktop/Notifications";
    auto reply = invoke(service,path,service,"Notify", {"Guest test",0u,"","Session bus","Guest notification",
                                                       QStringList{},QVariantMap{},0});
    if (reply.arguments().isEmpty() || reply.type() != QDBusMessage::ReplyMessage) return 1;
    uint id = reply.arguments().first().toUInt();
    if (!id || invoke(service,path,service,"CloseNotification",{id}).type() != QDBusMessage::ReplyMessage)
        return 1;
    DesktopCheck check;
    QString desktop = "/org/freedesktop/portal/desktop", portal = "org.freedesktop.portal.Desktop";
    QString request = desktop + "/request/" + bus.baseService().mid(1).replace('.','_') + "/guesttest";
    if (!bus.connect(portal,request,"org.freedesktop.portal.Request","Response",
                     &check,SLOT(response(uint,QVariantMap)))) return 1;
    check.expected = picker && !save ? 1 : 0;
    if (save) check.expectedUri = "file:///data/home/portal-check.txt";
    QVariantMap options{{"handle_token","guesttest"}};
    if (save) {
        options.insert("current_folder", QByteArray("/data/home"));
        options.insert("current_name", "portal-check.txt");
    }
    QFile document("/data/portal-document.txt");
    if (app.arguments().contains("--check-open-file")) {
        if (!document.open(QIODevice::ReadOnly)) return 1;
        reply = invoke(portal, desktop, "org.freedesktop.portal.OpenURI", "OpenFile",
            {"", QVariant::fromValue(QDBusUnixFileDescriptor(document.handle())), options});
    } else reply = invoke(portal, desktop, picker ? "org.freedesktop.portal.FileChooser" : "org.freedesktop.portal.OpenURI",
                   picker ? (save ? "SaveFile" : "OpenFile") : "OpenURI",
                   {"", picker ? "Guest file picker" : "http://127.0.0.1/",
                    options});
    if (reply.type() != QDBusMessage::ReplyMessage || reply.arguments().isEmpty() ||
        reply.arguments().first().value<QDBusObjectPath>().path() != request) return 1;
    if (picker) { puts("file picker requested"); fflush(stdout); }
    QTimer::singleShot(10000,&app,[]{QCoreApplication::exit(2);});
    return app.exec();
}

int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    auto bus = QDBusConnection::sessionBus();
    if (app.arguments().contains("--check-desktop") || app.arguments().contains("--check-open-file")) return checkDesktop(app,bus,false);
    if (app.arguments().contains("--check-picker")) return checkDesktop(app,bus,true);
    if (app.arguments().contains("--check-save")) return checkDesktop(app,bus,true,true);
    if (app.arguments().contains("--check-fd")) {
        QFile file("/etc/dbus-1/session.conf");
        if (!file.open(QIODevice::ReadOnly) || !file.seek(1)) return 2;
        auto request = QDBusMessage::createMethodCall("org.yarixos.Echo", "/echo", "org.yarixos.Echo", "ReadFile");
        request << QVariant::fromValue(QDBusUnixFileDescriptor(file.handle()));
        auto reply = bus.call(request,QDBus::Block,5000);
        if (reply.type()!=QDBusMessage::ReplyMessage || reply.arguments().isEmpty() ||
            !reply.arguments().first().toString().startsWith("busconfig>")) {
            fprintf(stderr,"descriptor exchange failed: %s %s\n",qPrintable(reply.errorMessage()),
                qPrintable(reply.arguments().value(0).toString()));
            return 1;
        }
        puts("session descriptor received");
        return 0;
    }
    Echo echo;
    if (!bus.registerVirtualObject(QStringLiteral("/echo"), &echo) ||
        !bus.registerService(QStringLiteral("org.yarixos.Echo"))) {
        fprintf(stderr, "Qt session bus: %s\n", qPrintable(bus.lastError().message()));
        return 1;
    }
    puts("Qt D-Bus echo ready");
    fflush(stdout);
    return app.exec();
}

#include "main.moc"
