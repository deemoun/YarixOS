#pragma once
#include <QImage>
#include <QMap>

class Pdf {
    QMap<int, QByteArray> objects;
    QList<int> pages;

  public:
    int load(const QByteArray &bytes);
    QImage render(int index);
};
