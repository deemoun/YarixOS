// Read-only, in-process document previews. No external links or embedded code.
#include "pdf.h"
#include "qtzipreader.h"
#include <QAbstractTableModel>
#include <QApplication>
#include <QBuffer>
#include <QDir>
#include <QFileInfo>
#include <QHeaderView>
#include <QImageReader>
#include <QLabel>
#include <QMainWindow>
#include <QPainter>
#include <QScrollArea>
#include <QShortcut>
#include <QStackedWidget>
#include <QStatusBar>
#include <QTableView>
#include <QToolBar>
#include <QXmlStreamReader>

namespace {
constexpr int MiB = 1024 * 1024;
QString columnName(int n) {
    QString s;
    for (++n; n; n = (n - 1) / 26)
        s.prepend(QChar('A' + (n - 1) % 26));
    return s;
}

class Sheet : public QAbstractTableModel {
    QHash<int, QString> cells;
    int rows = 0, cols = 0;

  public:
    int rowCount(const QModelIndex & = {}) const override { return rows; }
    int columnCount(const QModelIndex & = {}) const override { return cols; }
    QVariant data(const QModelIndex &i, int role) const override {
        if (role == Qt::DisplayRole || role == Qt::ToolTipRole)
            return cells.value(i.row() * 1024 + i.column());
        return {};
    }
    QVariant headerData(int i, Qt::Orientation o, int role) const override {
        if (role != Qt::DisplayRole)
            return {};
        return o == Qt::Horizontal ? columnName(i) : QString::number(i + 1);
    }
    bool put(int row, int col, const QString &s) {
        if (row < 0 || row >= 100000 || col < 0 || col >= 1024 || cells.size() >= 100000)
            return false;
        rows = qMax(rows, row + 1);
        cols = qMax(cols, col + 1);
        if (!s.isEmpty())
            cells.insert(row * 1024 + col, s);
        return true;
    }
    bool csv(QString text, QChar sep) {
        int r = 0, c = 0;
        bool quoted = false;
        QString field;
        if (text.startsWith(QChar(0xfeff)))
            text.remove(0, 1);
        for (int i = 0; i < text.size(); ++i) {
            auto ch = text.at(i);
            if (ch == '"' && (quoted || field.isEmpty())) {
                if (quoted && i + 1 < text.size() && text.at(i + 1) == '"') {
                    field += ch;
                    ++i;
                } else
                    quoted = !quoted;
            } else if (!quoted && (ch == sep || ch == '\n' || ch == '\r')) {
                if (!put(r, c++, field))
                    return false;
                field.clear();
                if (ch != sep) {
                    ++r;
                    c = 0;
                    if (ch == '\r' && i + 1 < text.size() && text.at(i + 1) == '\n')
                        ++i;
                }
            } else
                field += ch;
        }
        return !quoted && ((!c && field.isEmpty()) || put(r, c, field)) && rows;
    }
    bool xml(const QByteArray &bytes, const QStringList &shared) {
        QXmlStreamReader x(bytes);
        int row = -1, col = 0;
        QString type, value, formula;
        while (!x.atEnd()) {
            x.readNext();
            if (x.isStartElement()) {
                auto a = x.attributes();
                if (x.name() == u"row") {
                    row = a.hasAttribute("r") ? a.value("r").toInt() - 1 : row + 1;
                    if (row < 0 || row >= 100000)
                        return false;
                    col = 0;
                } else if (x.name() == u"c") {
                    value.clear();
                    formula.clear();
                    type = a.value("t").toString();
                    int n = 0;
                    for (auto ch : a.value("r")) {
                        if (ch < 'A' || ch > 'Z')
                            break;
                        n = n * 26 + ch.unicode() - 'A' + 1;
                        if (n > 1024)
                            return false;
                    }
                    if (n)
                        col = n - 1;
                } else if (x.name() == u"v" || x.name() == u"t")
                    value += x.readElementText();
                else if (x.name() == u"f")
                    formula = x.readElementText();
            } else if (x.isEndElement() && x.name() == u"c") {
                if (type == "s")
                    value = shared.value(value.toInt());
                else if (type == "b")
                    value = value == "1" ? "TRUE" : "FALSE";
                if (value.isEmpty() && !formula.isEmpty())
                    value = "=" + formula;
                if (!put(row, col++, value))
                    return false;
            }
        }
        return !x.hasError();
    }
};

using Links = QHash<QString, QString>;
class Office {
    QtZipReader zip;
    QHash<QString, int> sizes;
    int budget = 0;

  public:
    QStringList parts, names, shared;
    QSizeF slideSize{12192000, 6858000};
    Office(const QString &path) : zip(path) {}
    QByteArray read(const QString &path) {
        int size = sizes.value(path);
        if (size <= 0 || size > 12 * MiB || size > budget)
            return {};
        budget -= size;
        auto bytes = zip.fileData(path);
        return bytes.size() == size ? bytes : QByteArray();
    }
    Links links(const QString &part) {
        QFileInfo f(part);
        QXmlStreamReader x(read(f.path() + "/_rels/" + f.fileName() + ".rels"));
        Links result;
        while (!x.atEnd()) {
            x.readNext();
            if (!x.isStartElement() || x.name() != u"Relationship")
                continue;
            auto a = x.attributes();
            if (a.value("TargetMode") == u"External")
                continue;
            QString dest = a.value("Target").toString();
            result[a.value("Id").toString()] =
                QDir::cleanPath(dest.startsWith('/') ? dest.mid(1) : f.path() + "/" + dest);
        }
        return result;
    }
    bool load(bool slides) {
        budget = 24 * MiB;
        if (zip.count() > 8192)
            return false;
        for (auto &f : zip.fileInfoList()) {
            if (sizes.contains(f.filePath))
                return false;
            if (f.size > 0 && f.size <= 12 * MiB)
                sizes.insert(f.filePath, int(f.size));
        }
        QString part = slides ? "ppt/presentation.xml" : "xl/workbook.xml";
        auto rel = links(part);
        QXmlStreamReader x(read(part));
        while (!x.atEnd()) {
            x.readNext();
            if (!x.isStartElement())
                continue;
            auto a = x.attributes();
            if (slides && x.name() == u"sldSz")
                slideSize = {a.value("cx").toDouble(), a.value("cy").toDouble()};
            if (slides ? x.name() == u"sldId" : x.name() == u"sheet") {
                QString dst = rel.value(a.value("r:id").toString());
                if (!sizes.contains(dst) || parts.size() >= 2048)
                    return false;
                parts << dst;
                names << a.value("name").toString();
            }
        }
        if (x.hasError() || parts.isEmpty() || slideSize.width() < 1000 || slideSize.height() < 1000)
            return false;
        if (!slides && sizes.contains("xl/sharedStrings.xml")) {
            QXmlStreamReader strings(read("xl/sharedStrings.xml"));
            while (!strings.atEnd()) {
                strings.readNext();
                if (strings.isStartElement() && strings.name() == u"si") {
                    if (shared.size() >= 100000)
                        return false;
                    shared << strings.readElementText(QXmlStreamReader::IncludeChildElements);
                }
            }
            if (strings.hasError())
                return false;
        }
        return true;
    }
    QByteArray page(int i) {
        budget = 24 * MiB;
        return read(parts.at(i));
    }
    QImage slide(int i) {
        QXmlStreamReader x(page(i));
        auto rel = links(parts.at(i));
        double scale = qMin(1280. / slideSize.width(), 960. / slideSize.height());
        QImage frame((slideSize * scale).toSize(), QImage::Format_RGB32);
        frame.fill(Qt::white);
        QPainter p(&frame);
        p.setRenderHint(QPainter::Antialiasing);
        QRectF box;
        QString text, image, shape;
        QColor fill, ink;
        bool inText = false, bold = false;
        int font = 0, y = 28, count = 0, pixels = 16000000;
        while (!x.atEnd()) {
            x.readNext();
            auto n = x.name();
            if (x.isStartElement()) {
                auto a = x.attributes();
                if (n == u"sp" || n == u"pic") {
                    if (++count > 1500)
                        return {};
                    box = {};
                    text.clear();
                    image.clear();
                    shape.clear();
                    fill = QColor();
                    ink = Qt::black;
                    inText = bold = false;
                    font = 0;
                } else if (n == u"off")
                    box.moveTo(a.value("x").toDouble() * scale, a.value("y").toDouble() * scale);
                else if (n == u"ext" && a.hasAttribute("cx"))
                    box.setSize({a.value("cx").toDouble() * scale, a.value("cy").toDouble() * scale});
                else if (n == u"prstGeom")
                    shape = a.value("prst").toString();
                else if (n == u"txBody")
                    inText = true;
                else if (n == u"srgbClr")
                    (inText ? ink : fill) = QColor("#" + a.value("val").toString());
                else if (n == u"rPr") {
                    bold |= a.value("b") == u"1";
                    if (!font)
                        font = int(a.value("sz").toInt() * 127. * scale);
                } else if (n == u"p" && !text.isEmpty())
                    text += '\n';
                else if (n == u"t")
                    text += x.readElementText();
                else if (n == u"blip")
                    image = rel.value(a.value("r:embed").toString());
            } else if (x.isEndElement() && (n == u"sp" || n == u"pic")) {
                if (!box.isValid()) {
                    box = QRectF(42, y, frame.width() - 84, count == 1 ? 78 : 138);
                    y += int(box.height()) + 8;
                }
                if (fill.isValid()) {
                    p.setBrush(fill);
                    p.setPen(Qt::NoPen);
                    if (shape == "ellipse")
                        p.drawEllipse(box);
                    else
                        p.drawRect(box);
                }
                if (!image.isEmpty()) {
                    auto bytes = read(image);
                    QBuffer buf(&bytes);
                    buf.open(QIODevice::ReadOnly);
                    QImageReader reader(&buf);
                    QSize s = reader.size();
                    if (s.isValid() && qint64(s.width()) * s.height() <= pixels) {
                        pixels -= s.width() * s.height();
                        p.drawImage(box, reader.read());
                    }
                }
                QFont f = p.font();
                f.setPixelSize(qBound(10, font ? font : (count == 1 ? 42 : 28), 150));
                f.setBold(bold);
                p.setFont(f);
                p.setPen(ink);
                p.drawText(box, Qt::AlignLeft | Qt::AlignVCenter | Qt::TextWordWrap, text);
            }
        }
        p.end();
        return x.hasError() ? QImage() : frame;
    }
};
} // namespace

int viewDocument(const QString &path) {
    QApplication::setApplicationDisplayName("Document Viewer");
    QMainWindow window;
    window.setWindowTitle(QFileInfo(path).fileName() + " — Document Viewer");
    auto bar = window.addToolBar("Navigation");
    bar->setMovable(false);
    auto previous = bar->addAction("Previous");
    auto next = bar->addAction("Next");
    bar->addSeparator();
    auto label = new QLabel;
    bar->addWidget(label);
    bar->addSeparator();
    auto minus = bar->addAction("−");
    auto fit = bar->addAction("Fit");
    auto plus = bar->addAction("+");
    auto fullscreen = bar->addAction("Full screen");
    auto stack = new QStackedWidget;
    window.setCentralWidget(stack);
    auto scroll = new QScrollArea;
    auto canvas = new QLabel;
    scroll->setWidget(canvas);
    scroll->setAlignment(Qt::AlignCenter);
    scroll->setBackgroundRole(QPalette::Dark);
    stack->addWidget(scroll);
    auto grid = new QTableView;
    grid->setAlternatingRowColors(true);
    grid->setEditTriggers(QAbstractItemView::NoEditTriggers);
    grid->setWordWrap(false);
    stack->addWidget(grid);
    auto error =
        new QLabel("Cannot preview this file. It may be damaged, encrypted, too large or unsupported.");
    error->setAlignment(Qt::AlignCenter);
    error->setWordWrap(true);
    stack->addWidget(error);
    window.resize(920, 650);
    window.show();

    QFile file(path);
    QString ext = QFileInfo(path).suffix().toLower();
    bool valid = file.open(QIODevice::ReadOnly) && file.size() > 0 && file.size() <= 32 * MiB;
    bool pdf = valid && file.peek(5) == "%PDF-";
    bool slides = !pdf && ext == "pptx";
    bool book = !pdf && ext == "xlsx";
    bool csv = !pdf && (ext == "csv" || ext == "tsv");
    Pdf document;
    std::unique_ptr<Office> office;
    int pages = 0, index = 0;
    if (pdf)
        pages = document.load(file.readAll());
    else if (valid && (slides || book)) {
        office.reset(new Office(path));
        if (office->load(slides))
            pages = office->parts.size();
    } else if (valid && csv && file.size() <= 8 * MiB)
        pages = 1;
    QImage image;
    double zoom = 1;
    if (pdf || slides)
        window.statusBar()->showMessage(
            "Basic preview   •   Some fonts, graphics and layout may be missing.");
    else if (book)
        window.statusBar()->showMessage(
            "Read only   •   Raw cell values and saved formula results. No recalculation.");
    auto resizePage = [&] {
        if (image.isNull())
            return;
        QSize size = scroll->viewport()->size() - QSize(16, 16);
        QSize display = image.size().scaled(size, Qt::KeepAspectRatio) * zoom;
        display = display.boundedTo(image.size() * 3);
        canvas->setPixmap(
            QPixmap::fromImage(image.scaled(display, Qt::KeepAspectRatio, Qt::SmoothTransformation)));
        canvas->adjustSize();
    };
    auto show = [&](int i) {
        index = i;
        zoom = 1;
        previous->setEnabled(index > 0);
        next->setEnabled(index + 1 < pages);
        bool ok = false;
        QString title;
        if (pages && (book || csv)) {
            auto model = new Sheet;
            model->setParent(grid);
            ok = book ? model->xml(office->page(i), office->shared)
                      : model->csv(QString::fromUtf8(file.readAll()), ext == "tsv" ? '\t' : ',');
            auto old = grid->model();
            grid->setModel(model);
            delete old;
            grid->horizontalHeader()->setDefaultSectionSize(152);
            grid->scrollToTop();
            title = (book ? office->names.value(i) : "Table") + "   " +
                    QString::number(model->rowCount()) + (model->rowCount() == 1 ? " row" : " rows");
            stack->setCurrentWidget(grid);
        } else if (pages) {
            image = pdf ? document.render(i) : office->slide(i);
            ok = !image.isNull();
            title = pdf ? "PDF preview" : "Slide preview";
            stack->setCurrentWidget(scroll);
            resizePage();
        }
        for (auto action : {minus, fit, plus})
            action->setVisible(ok && !book && !csv);
        if (!ok)
            stack->setCurrentWidget(error);
        label->setTextFormat(Qt::PlainText);
        label->setText(
            QString(" %1   %2 / %3  ").arg(title.left(40)).arg(pages ? i + 1 : 0).arg(pages));
    };
    QObject::connect(previous, &QAction::triggered, [&] {
        if (index > 0)
            show(index - 1);
    });
    QObject::connect(next, &QAction::triggered, [&] {
        if (index + 1 < pages)
            show(index + 1);
    });
    QObject::connect(minus, &QAction::triggered, [&] {
        zoom = qMax(.5, zoom / 1.25);
        resizePage();
    });
    QObject::connect(plus, &QAction::triggered, [&] {
        zoom = qMin(3., zoom * 1.25);
        resizePage();
    });
    QObject::connect(fit, &QAction::triggered, [&] {
        zoom = 1;
        resizePage();
    });
    QObject::connect(fullscreen, &QAction::triggered, [&] {
        if (window.isFullScreen())
            window.showNormal();
        else
            window.showFullScreen();
        resizePage();
    });
    previous->setShortcut(QKeySequence(Qt::Key_PageUp));
    next->setShortcut(QKeySequence(Qt::Key_PageDown));
    fullscreen->setShortcut(QKeySequence(Qt::Key_F11));
    show(0);
    return QApplication::exec();
}
