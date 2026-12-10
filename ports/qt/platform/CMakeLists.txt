qt_internal_add_plugin(QYarixIntegrationPlugin
    OUTPUT_NAME qyarix
    PLUGIN_TYPE platforms
    DEFAULT_IF "yarix" IN_LIST QT_QPA_PLATFORMS
    SOURCES integration.cpp
    LIBRARIES Qt::Core Qt::Gui Qt::GuiPrivate)
