// A deliberately small preview renderer for classic PDFs. No scripts, external
// resources, form actions or file extraction. Unrecognized operators are skipped.
#include "pdf.h"
#include <QBuffer>
#include <QImageReader>
#include <QPainter>
#include <QPainterPath>
#include <QRegularExpression>
#include <QSet>
#include <zlib.h>

namespace {
using Re = QRegularExpression;
constexpr int MiB = 1024 * 1024;
QString header(const QByteArray &obj) {
    auto end = obj.indexOf("stream");
    return QString::fromLatin1(obj.constData(), qMin<qsizetype>(end < 0 ? obj.size() : end, 65536));
}

QList<int> refs(const QString &dict, const QString &key) {
    auto match = Re("/" + key + R"(\s*(\[[^\]]*\]|\d+\s+\d+\s+R))").match(dict);
    QList<int> result;
    static const Re ref(R"((\d+)\s+\d+\s+R)");
    auto ids = ref.globalMatch(match.captured(1));
    while (ids.hasNext())
        result << ids.next().captured(1).toInt();
    return result;
}

// ASCII85 often wraps deflated streams in print and export tools.
QByteArray ascii85(const QByteArray &bytes) {
    QByteArray out;
    quint64 value = 0;
    int count = 0;
    auto emitGroup = [&](int n) {
        for (int j = 0; j < n; ++j)
            out.append(char(value >> (24 - j * 8)));
        count = 0;
        value = 0;
    };
    for (uchar c : bytes) {
        if (c <= 32)
            continue;
        if (c == '~')
            break;
        if (c == 'z' && count == 0) {
            emitGroup(4);
            continue;
        }
        if (c < '!' || c > 'u' || out.size() > 16 * MiB)
            return {};
        value = value * 85 + (c - '!');
        if (++count == 5)
            emitGroup(4);
    }
    if (count == 1)
        return {};
    if (count) {
        for (int j = count; j < 5; ++j)
            value = value * 85 + 84;
        emitGroup(count - 1);
    }
    return out;
}

QByteArray decode(const QByteArray &obj, int &budget) {
    auto pos = obj.indexOf("stream"), end = obj.lastIndexOf("endstream");
    if (pos < 0 || end <= pos + 6 || budget <= 0)
        return {};
    QString dict = header(obj);
    pos += 6;
    if (obj.at(pos) == '\r')
        ++pos;
    if (pos < end && obj.at(pos) == '\n')
        ++pos;
    if (end <= pos || end - pos > budget)
        return {};
    auto input = obj.mid(pos, end - pos);
    if (dict.contains("/ASCII85Decode"))
        input = ascii85(input);
    if (input.isEmpty())
        return {};
    if (!dict.contains("/FlateDecode")) {
        if (dict.contains("/Filter") && !dict.contains("/DCTDecode"))
            return {};
        budget -= input.size();
        return input;
    }
    QByteArray out;
    for (int n = qMin(budget, 65536);; n = qMin(budget, n * 2)) {
        out.resize(n);
        ulong size = n;
        int rc = uncompress(reinterpret_cast<Bytef *>(out.data()), &size,
                            reinterpret_cast<const Bytef *>(input.constData()), input.size());
        if (rc == Z_OK) {
            out.resize(size);
            budget -= size;
            return out;
        }
        if (rc != Z_BUF_ERROR || n == budget)
            return {};
    }
}

// Consume literal strings (including nested parentheses and octal escapes)
// separately so a string can never become a drawing operator.
QByteArray token(const QByteArray &s, qsizetype &i) {
    while (i < s.size()) {
        char c = s.at(i);
        if (c == '%') {
            while (i < s.size() && s.at(i) != '\n' && s.at(i) != '\r')
                ++i;
        } else if (uchar(c) <= 32)
            ++i;
        else
            break;
    }
    if (i >= s.size())
        return {};
    qsizetype start = i;
    char c = s.at(i++);
    if (c == '(') {
        QByteArray out("(");
        int depth = 1;
        while (i < s.size() && depth) {
            c = s.at(i++);
            if (c == '\\' && i < s.size()) {
                c = s.at(i++);
                if (c == '\r' || c == '\n') {
                    if (c == '\r' && i < s.size() && s.at(i) == '\n')
                        ++i;
                    continue;
                }
                if (c >= '0' && c <= '7') {
                    int v = c - '0';
                    for (int k = 0; k < 2 && i < s.size() && s.at(i) >= '0' && s.at(i) <= '7'; ++k)
                        v = v * 8 + s.at(i++) - '0';
                    c = char(v);
                } else if (c == 'n')
                    c = '\n';
                else if (c == 'r')
                    c = '\r';
                else if (c == 't')
                    c = '\t';
            } else if (c == '(')
                ++depth;
            else if (c == ')' && !--depth)
                break;
            out += c;
        }
        return out;
    }
    if (c == '<' && i < s.size() && s.at(i) != '<') {
        auto end = s.indexOf('>', i);
        if (end < 0) {
            i = s.size();
            return {};
        }
        auto bytes = QByteArray::fromHex(s.mid(i, end - i));
        i = end + 1;
        return bytes.prepend('(');
    }
    if (c != '[' && c != ']' && c != '<' && c != '>')
        while (i < s.size() && uchar(s.at(i)) > 32 && !QByteArrayView("[]()<>/%").contains(s.at(i)))
            ++i;
    return s.mid(start, i - start);
}

// Qt embeds subset fonts with two-byte glyph IDs and a ToUnicode CMap.
// Read the array and sequential bfrange forms without expanding arbitrary ranges.
using Glyphs = QHash<int, QString>;
int glyphId(const QByteArray &s) {
    return s.size() == 3 && s.front() == '(' ? (uchar(s[1]) << 8) | uchar(s[2]) : -1;
}

Glyphs readGlyphs(const QByteArray &data) {
    Glyphs glyphs;
    qsizetype pos = 0;
    while (pos < data.size()) {
        if (token(data, pos) != "beginbfrange")
            continue;
        while (pos < data.size()) {
            const auto start = token(data, pos);
            if (start == "endbfrange")
                break;
            const int first = glyphId(start);
            const int last = glyphId(token(data, pos));
            const auto target = token(data, pos);
            if (first < 0 || last < first || last - first + 1 > 8192 - glyphs.size())
                return {};
            if (target == "[") {
                for (int key = first; key <= last; ++key) {
                    const auto s = token(data, pos);
                    if (s.size() < 3 || s.size() > 33 || s.size() % 2 == 0 || s.front() != '(')
                        return {};
                    QString text;
                    for (int j = 1; j < s.size(); j += 2)
                        text += QChar((uchar(s[j]) << 8) | uchar(s[j + 1]));
                    glyphs.insert(key, text);
                }
                if (token(data, pos) != "]")
                    return {};
            } else {
                const int base = glyphId(target);
                if (base < 0 || base + last - first > 65535)
                    return {};
                for (int key = first; key <= last; ++key)
                    glyphs.insert(key, QString(QChar(base + key - first)));
            }
        }
    }
    return glyphs;
}

struct State {
    Glyphs glyphs;
    QTransform text, line;
    double size = 12, leading = 0;
    QColor fill = Qt::black;
};

bool paint(QPainter &p, const QByteArray &s, const QMap<int, QByteArray> &objects,
           const QString &resources, int &budget) {
    QList<QByteArray> args;
    QList<State> saved;
    State state;
    QHash<QByteArray, Glyphs> fonts;
    QPainterPath path;
    bool drew = false;
    int ops = 0, images = 0;
    auto num = [&](int n) {
        double v = args.value(args.size() - n).toDouble();
        return qIsFinite(v) ? qBound(-100000., v, 100000.) : 0.;
    };
    auto matrix = [&] { return QTransform(num(6), num(5), num(4), num(3), num(2), num(1)); };
    auto move = [&](double x, double y) {
        state.line.translate(x, y);
        state.text = state.line;
    };
    qsizetype i = 0;
    while (i < s.size() && ++ops < 250000) {
        auto op = token(s, i);
        if (op.isEmpty() || op == "BI" || op.size() > 65536 || path.elementCount() > 20000)
            break;
        if (op == "[" || op == "]")
            continue;
        if (op.startsWith('(') || op.startsWith('/') ||
            QByteArrayView("+-.0123456789").contains(op.at(0))) {
            if (args.size() >= 8192)
                break;
            args << op;
            continue;
        }
        if (op == "q") {
            if (saved.size() >= 64)
                break;
            saved << state;
            p.save();
        } else if (op == "Q" && !saved.isEmpty()) {
            state = saved.takeLast();
            p.restore();
        } else if (op == "cm")
            p.setTransform(matrix(), true);
        else if (op == "BT")
            state.text = state.line = QTransform();
        else if (op == "Tf") {
            state.size = qBound(.1, qAbs(num(1)), 1000.);
            const auto name = args.value(args.size() - 2).mid(1);
            if (!fonts.contains(name) && fonts.size() < 32 && name.size() <= 128) {
                const auto id = refs(resources, Re::escape(QString::fromLatin1(name))).value(0);
                const auto font = header(objects.value(id));
                const auto cmap = refs(font, "ToUnicode").value(0);
                Glyphs glyphs;
                if (cmap && font.contains("/Identity-H")) {
                    const auto data = decode(objects.value(cmap), budget);
                    if (data.size() <= MiB)
                        glyphs = readGlyphs(data);
                }
                fonts.insert(name, glyphs);
            }
            state.glyphs = fonts.value(name);
        } else if (op == "TL")
            state.leading = num(1);
        else if (op == "Tm")
            state.text = state.line = matrix();
        else if (op == "Td" || op == "TD") {
            if (op == "TD")
                state.leading = -num(1);
            move(num(2), num(1));
        } else if (op == "T*")
            move(0, -state.leading);
        else if (op == "Tj" || op == "TJ" || op == "'" || op == "\"") {
            if (op == "'" || op == "\"")
                move(0, -state.leading);
            for (const auto &arg : args) {
                if (!arg.startsWith('(')) {
                    if (op == "TJ")
                        state.text.translate(-arg.toDouble() * state.size / 1000., 0);
                    continue;
                }
                QString text;
                if (state.glyphs.isEmpty()) {
                    text = QString::fromLatin1(arg.constData() + 1, arg.size() - 1);
                } else {
                    for (int j = 1; j + 1 < arg.size(); j += 2)
                        text += state.glyphs.value((uchar(arg[j]) << 8) | uchar(arg[j + 1]));
                }
                p.save();
                p.setTransform(state.text, true);
                p.scale(state.size / 32., -state.size / 32.);
                QFont font;
                font.setPixelSize(32);
                p.setFont(font);
                p.setPen(state.fill);
                p.drawText(QPointF(0, 0), text);
                state.text.translate(p.fontMetrics().horizontalAdvance(text) * state.size / 32., 0);
                p.restore();
                drew = true;
            }
        } else if (op == "rg" || op == "RG" || op == "g" || op == "G") {
            auto channel = [&](int n) { return qBound(0., num(n), 1.); };
            QColor color = op.size() == 1 ? QColor::fromRgbF(channel(1), channel(1), channel(1))
                                          : QColor::fromRgbF(channel(3), channel(2), channel(1));
            if (op == "rg" || op == "g")
                state.fill = color;
            else {
                auto pen = p.pen();
                pen.setColor(color);
                p.setPen(pen);
            }
        } else if (op == "w") {
            auto pen = p.pen();
            pen.setWidthF(qBound(0., num(1), 100.));
            p.setPen(pen);
        } else if (op == "m")
            path.moveTo(num(2), num(1));
        else if (op == "l")
            path.lineTo(num(2), num(1));
        else if (op == "c")
            path.cubicTo(num(6), num(5), num(4), num(3), num(2), num(1));
        else if (op == "re")
            path.addRect(num(4), num(3), num(2), num(1));
        else if (op == "h")
            path.closeSubpath();
        else if (op == "n")
            path = QPainterPath();
        else if (op == "S" || op == "s" || op == "f" || op == "f*" || op == "F" || op == "B" ||
                 op == "B*") {
            if (op == "s")
                path.closeSubpath();
            if (!op.endsWith('*'))
                path.setFillRule(Qt::WindingFill);
            if (op != "s" && op != "S")
                p.fillPath(path, state.fill);
            if (op == "s" || op == "S" || op.startsWith('B'))
                p.strokePath(path, p.pen());
            path = QPainterPath();
            drew = true;
        } else if (op == "Do" && !args.isEmpty() && ++images <= 32) {
            auto id = refs(resources, Re::escape(QString::fromLatin1(args.last().mid(1)))).value(0);
            auto obj = objects.value(id);
            auto dict = header(obj);
            if (dict.contains("/DCTDecode")) {
                auto bytes = decode(obj, budget);
                QBuffer buf(&bytes);
                buf.open(QIODevice::ReadOnly);
                QImageReader reader(&buf, "jpeg");
                auto size = reader.size();
                if (size.isValid() && qint64(size.width()) * size.height() <= 12000000) {
                    if (size.width() > 1600 || size.height() > 1600)
                        reader.setScaledSize(size.scaled(1600, 1600, Qt::KeepAspectRatio));
                    auto image = reader.read();
                    p.save();
                    p.translate(0, 1);
                    p.scale(1, -1);
                    p.drawImage(QRectF(0, 0, 1, 1), image);
                    p.restore();
                    drew |= !image.isNull();
                }
            }
        }
        args.clear();
    }
    for (int j = 0; j < saved.size(); ++j)
        p.restore();
    return drew;
}
} // namespace

int Pdf::load(const QByteArray &bytes) {
    if (bytes.contains("/Encrypt"))
        return 0;
    static const Re object(R"((?:^|\s)(\d+)\s+\d+\s+obj\b)");
    QString source = QString::fromLatin1(bytes);
    int root = 0;
    qsizetype pos = 0;
    while (pos < bytes.size()) {
        auto m = object.match(source, pos);
        if (!m.hasMatch())
            break;
        auto end = bytes.indexOf("endobj", m.capturedEnd());
        if (end < 0 || objects.size() >= 16000)
            return 0;
        int id = m.captured(1).toInt();
        objects[id] = bytes.mid(m.capturedEnd(), end - m.capturedEnd());
        auto dict = header(objects[id]);
        if (dict.contains(Re(R"(/Type\s*/Catalog\b)")))
            root = refs(dict, "Pages").value(0);
        pos = end + 6;
    }
    // PDF 1.5 may store small dictionaries in a compressed object stream.
    int budget = 16 * MiB;
    const auto ids = objects.keys();
    for (int id : ids) {
        const auto obj = objects.value(id);
        const auto dict = header(obj);
        if (!dict.contains("/ObjStm"))
            continue;
        int count = Re(R"(/N\s+(\d+))").match(dict).captured(1).toInt();
        int first = Re(R"(/First\s+(\d+))").match(dict).captured(1).toInt();
        auto data = decode(obj, budget);
        if (count <= 0 || count > 16000 - objects.size() || first <= 0 || first >= data.size())
            return 0;
        QList<int> keys, offsets;
        qsizetype at = 0;
        for (int j = 0; j < count; ++j) {
            int key = token(data, at).toInt();
            int offset = token(data, at).toInt();
            if (key <= 0 || at > first || offset < 0 || offset >= data.size() - first ||
                (!offsets.isEmpty() && offset + first <= offsets.last()))
                return 0;
            keys << key;
            offsets << offset + first;
        }
        offsets << data.size();
        for (int j = 0; j < count; ++j) {
            if (objects.contains(keys[j]))
                continue;
            auto body = data.mid(offsets[j], offsets[j + 1] - offsets[j]);
            objects.insert(keys[j], body);
            auto info = header(body);
            if (info.contains("/Catalog"))
                root = refs(info, "Pages").value(0);
        }
    }
    QSet<int> seen;
    QList<int> pending{root};
    while (!pending.isEmpty()) {
        int id = pending.takeLast();
        if (!id || seen.contains(id))
            continue;
        seen.insert(id);
        auto dict = header(objects.value(id));
        if (dict.contains(Re(R"(/Type\s*/Page\b)")))
            pages << id;
        else {
            auto kids = refs(dict, "Kids");
            if (kids.size() + pending.size() > 16000)
                return 0;
            while (!kids.isEmpty())
                pending << kids.takeLast();
        }
    }
    return pages.size();
}

QImage Pdf::render(int index) {
    QString page = header(objects.value(pages.at(index)));
    QString inherited = page;
    for (int i = 0; i < 12; ++i) {
        int id = refs(inherited, "Parent").value(0);
        if (!id)
            break;
        inherited = header(objects.value(id));
        page += " " + inherited;
    }
    auto box = Re(R"(/MediaBox\s*\[\s*([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s+([-\d.]+))").match(page);
    double left = box.captured(1).toDouble(), bottom = box.captured(2).toDouble();
    double w = box.hasMatch() ? box.captured(3).toDouble() - left : 612;
    double h = box.hasMatch() ? box.captured(4).toDouble() - bottom : 792;
    if (w < 1 || h < 1 || w > 100000 || h > 100000)
        return {};
    double scale = 1500. / qMax(w, h);
    QImage image(qMax(1, int(w * scale)), qMax(1, int(h * scale)), QImage::Format_RGB32);
    image.fill(Qt::white);
    QPainter p(&image);
    p.setRenderHint(QPainter::Antialiasing);
    p.scale(scale, -scale);
    p.translate(-left, -bottom - h);
    int budget = 16 * MiB;
    QByteArray content;
    auto streams = refs(page, "Contents");
    if (streams.size() > 256)
        return {};
    for (int id : streams) {
        content += decode(objects.value(id), budget);
        content += '\n';
    }
    auto resources = header(objects.value(refs(page, "Resources").value(0)));
    bool ok = paint(p, content, objects, page + resources, budget);
    p.end();
    return ok ? image : QImage();
}
