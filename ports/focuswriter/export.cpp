// SPDX-License-Identifier: GPL-3.0-or-later
#include "document.h"
#include "stack.h"
#include <QAbstractTextDocumentLayout>
#include <QFileDialog>
#include <QMessageBox>
#include <QPainter>
#include <QPdfWriter>
#include <QPrinter>
#include <QSaveFile>
#include <QTextBlock>
#include <QTextEdit>
#include <memory>

namespace {
// Paginate a private copy so the editor keeps its cursor, undo stack and dirty flag.
bool writePdf(QIODevice &output, Document &source, const QPageLayout &page) {
    QPdfWriter pdf(&output);
    pdf.setCreator("FocusWriter on YarixOS");
    pdf.setTitle(source.title());
    pdf.setResolution(96);
    if (!pdf.setPageLayout(page) || pdf.width() <= 0 || pdf.height() <= 0)
        return false;

    std::unique_ptr<QTextDocument> doc(source.text()->document()->clone());
    doc->setUndoRedoEnabled(false);
    doc->setDocumentMargin(0);
    auto *layout = doc->documentLayout();
    layout->setPaintDevice(&pdf);
    // FocusWriter stores heading levels as block properties.
    for (auto block = doc->begin(); block.isValid(); block = block.next()) {
        int heading = block.blockFormat().property(QTextFormat::UserProperty).toInt();
        if (heading > 0 && heading <= 6) {
            QTextCursor cursor(block);
            cursor.movePosition(QTextCursor::EndOfBlock, QTextCursor::KeepAnchor);
            QTextCharFormat style;
            style.setProperty(QTextFormat::FontSizeAdjustment, 4 - heading);
            style.setFontWeight(QFont::Bold);
            cursor.mergeCharFormat(style);
        }
    }
    doc->setPageSize(QSizeF(pdf.width(), pdf.height()));
    const int count = doc->pageCount();
    QPainter painter;
    if (count < 1 || !painter.begin(&pdf))
        return false;
    QAbstractTextDocumentLayout::PaintContext context;
    context.palette.setColor(QPalette::Text, Qt::black);
    for (int i = 0; i < count; ++i) {
        if (i && !pdf.newPage())
            return false;
        const qreal top = qreal(i) * pdf.height();
        context.clip = QRectF(0, top, pdf.width(), pdf.height());
        painter.save();
        painter.translate(0, -top);
        painter.setClipRect(context.clip);
        layout->draw(&painter, context);
        painter.restore();
    }
    return painter.end();
}
}

void Stack::exportPdf() {
    if (!m_current_document)
        return;
    const auto source = m_current_document->filename();
    const QFileInfo info(source);
    QFileDialog dialog(this, tr("Export as PDF"), source.isEmpty() ? "/data" : info.absolutePath(),
                       tr("PDF documents (*.pdf)"));
    dialog.setAcceptMode(QFileDialog::AcceptSave);
    dialog.setDefaultSuffix("pdf");
    dialog.selectFile((source.isEmpty() ? tr("Untitled") : info.completeBaseName()) + ".pdf");
    if (dialog.exec() != QDialog::Accepted || dialog.selectedFiles().isEmpty())
        return;
    const auto path = dialog.selectedFiles().first();
    if (!path.endsWith(".pdf", Qt::CaseInsensitive) || (!source.isEmpty() && QFileInfo(path) == info)) {
        QMessageBox::warning(this, tr("Export as PDF"), tr("Choose a separate file ending in .pdf."));
        return;
    }

    initPrinter();
    QSaveFile output(path);
    if (!output.open(QIODevice::WriteOnly) ||
        !writePdf(output, *m_current_document, m_printer->pageLayout()) ||
        output.error() != QFileDevice::NoError || !output.commit()) {
        QMessageBox::critical(this, tr("Export as PDF"),
                              tr("Could not export %1.\n%2").arg(path, output.errorString()));
    }
}
