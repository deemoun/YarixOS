#include <qpa/qplatformintegrationplugin.h>

class LinuxWindowPlugin final : public QPlatformIntegrationPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID "org.qt-project.Qt.QPA.QPlatformIntegrationFactoryInterface.5.3" FILE "window.json")
public:
    QPlatformIntegration *create(const QString &, const QStringList &) override;
};
