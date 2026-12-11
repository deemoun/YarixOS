#include <QCoreApplication>
#include <QDBusConnection>
#include <QDBusError>
#include <QDBusMessage>
#include <QDBusVirtualObject>
#include <QTimer>
#include <QDBusObjectPath>
#include <QVariantMap>
#include <cstdio>

class Echo final : public QDBusVirtualObject {
public:
    QString introspect(const QString &) const override {
        return QStringLiteral("<interface name=\"org.yarixos.Echo\"><method name=\"Echo\"><arg direction=\"in\" type=\"s\"/><arg direction=\"out\" type=\"s\"/></method></interface>");
    }

    bool handleMessage(const QDBusMessage &message, const QDBusConnection &bus) override {
        if (message.interface() != QStringLiteral("org.yarixos.Echo") ||
            message.member() != QStringLiteral("Echo") || message.signature() != QStringLiteral("s"))
            return false;
        return bus.send(message.createReply(QStringLiteral("Qt received: ") +
                                            message.arguments().front().toString()));
    }
};

class DesktopCheck : public QObject {
    Q_OBJECT
public slots:
    void response(uint status, const QVariantMap &) {
        printf("portal response %u\n", status);
        QCoreApplication::exit(status ? 1 : 0);
    }
};

static int checkDesktop(QCoreApplication &app, QDBusConnection &bus) {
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
    reply = invoke(portal,desktop,"org.freedesktop.portal.OpenURI","OpenURI",
                   {"","http://127.0.0.1/",QVariantMap{{"handle_token","guesttest"}}});
    if (reply.type() != QDBusMessage::ReplyMessage || reply.arguments().isEmpty() ||
        reply.arguments().first().value<QDBusObjectPath>().path() != request) return 1;
    QTimer::singleShot(10000,&app,[]{QCoreApplication::exit(2);});
    return app.exec();
}

int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    auto bus = QDBusConnection::sessionBus();
    if (app.arguments().contains("--check-desktop")) return checkDesktop(app,bus);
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
