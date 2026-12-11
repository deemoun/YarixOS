#include "MainWindow.h"
#include "Panel.h"

#include <QFile>
#include <QInputDialog>
#include <QMessageBox>
#include <QPushButton>
#include <QThread>
#include <QCloseEvent>
#include <QSplitter>
#include <QLineEdit>
#include <QVBoxLayout>
#include <QWidget>
#include <QDir>
#include <QKeyEvent> // For key event handling
#include <QStandardItemModel>
#include <QTableView>

MainWindow::MainWindow(QWidget *parent)
    : QMainWindow(parent)
{
    setupUi();

    panels[0]->currentPath = "/shared";
    panels[1]->currentPath = "/data/home";
    for (auto & panel : panels)
        panel->loadDirectory();

    setWindowTitle("Gemini Commander");
    resize(920, 540);
    panels[0]->tableView->setFocus();
}

MainWindow::~MainWindow() {
    for (int i=0; i<panels.size(); i++)
        delete panels[i];
}

void MainWindow::setupUi()
{
    QWidget *centralWidget = new QWidget(this);
    QVBoxLayout *mainLayout = new QVBoxLayout(centralWidget);

    mainSplitter = new QSplitter(Qt::Horizontal, centralWidget);

    for (int i=0; i<numPanels; i++)
        panels.push_back(new Panel(mainSplitter));



    // Install event filters for Tab key handling
    for (int i = 0; i < panels.size(); ++i)
        panels[i]->tableView->installEventFilter(this);


    mainLayout->addWidget(mainSplitter);

    auto *actions = new QHBoxLayout;
    auto *copy = new QPushButton("F5  Copy", centralWidget);
    auto *rename = new QPushButton("F2  Rename", centralWidget);
    actions->addWidget(copy);
    actions->addWidget(rename);
    actions->addStretch();
    mainLayout->addLayout(actions);
    connect(copy, &QPushButton::clicked, this, &MainWindow::copyFile);
    connect(rename, &QPushButton::clicked, this, &MainWindow::renameFile);
    mainLayout->setStretchFactor(mainSplitter, 1);


    setCentralWidget(centralWidget);
    for (int i = 0; i < panels.size(); ++i)
        panels[i]->active(i==nPanel);
}

bool MainWindow::eventFilter(QObject *obj, QEvent *event)
{
    if (event->type() == QEvent::KeyPress) {
        QKeyEvent *keyEvent = static_cast<QKeyEvent*>(event);
        Qt::KeyboardModifiers modifiers = keyEvent->modifiers();
        if (keyEvent->key() == Qt::Key_Tab) {
            auto view = dynamic_cast<QTableView*> (obj);
            if (view) {
                int n = numberForWidget(view);
                int next = (n+1) % panels.size();
                panels[next]->tableView->setFocus();
                return true; // Event handled
            }
        } else if (modifiers == Qt::NoModifier && keyEvent->key() == Qt::Key_F5) {
            copyFile();
            return true;
        } else if (modifiers == Qt::NoModifier && keyEvent->key() == Qt::Key_F2) {
            renameFile();
            return true;
        }
    } else if (event->type() == QEvent::FocusIn) {
        auto view = dynamic_cast<QTableView*> (obj);
        if (view) {
            nPanel = numberForWidget(view);
            panels[nPanel]->active(true);
        }
    } else if (event->type() == QEvent::FocusOut) {
        auto view = dynamic_cast<QTableView*> (obj);
        if (view) {
            panels[numberForWidget(view)]->active(false);
        }
    }
    return QMainWindow::eventFilter(obj, event);
}

int MainWindow::numberForWidget(QTableView *widget) {
    for (int i=0; i<panels.size(); ++i)
        if (panels[i]->tableView == widget)
            return i;
    return -1;
}

class CopyJob final : public QThread {
public:
    QString source, destination, error;
    void run() override {
        QFile file(source);
        if (!file.copy(destination)) error = file.errorString();
    }
};

void MainWindow::closeEvent(QCloseEvent *event) {
    if (copying) event->ignore();
    else QMainWindow::closeEvent(event);
}

void MainWindow::copyFile() {
    if (copying) return;
    Panel *source = panels[nPanel], *target = panels[1 - nPanel];
    QString name = source->selectedName();
    if (name.isEmpty()) return;
    auto *job = new CopyJob;
    job->source = QDir(source->currentPath).filePath(name);
    job->destination = QDir(target->currentPath).filePath(name);
    if (!QFileInfo(job->source).isFile()) {
        delete job;
        QMessageBox::information(this, "Copy", "Select a regular file to copy.");
        return;
    }
    copying = true;
    connect(job, &QThread::finished, this, [this, job, target, name] {
        copying = false;
        if (!job->error.isEmpty()) QMessageBox::warning(this, "Copy failed", job->error);
        else if (QFileInfo(job->destination).absolutePath() == target->currentPath) {
            target->loadDirectory();
            target->selectName(name);
        }
        job->deleteLater();
    });
    job->start();
}

void MainWindow::renameFile() {
    Panel *panel = panels[nPanel];
    QString name = panel->selectedName();
    if (copying || name.isEmpty()) return;
    bool ok;
    QString next = QInputDialog::getText(this, "Rename", "New name", QLineEdit::Normal, name, &ok);
    if (!ok || next == name) return;
    if (next.isEmpty() || next == "." || next == ".." || next.contains('/') || next.contains(QChar::Null)) {
        QMessageBox::warning(this, "Rename", "Enter a single file name.");
        return;
    }
    QDir dir(panel->currentPath);
    if (!dir.rename(name, next)) {
        QMessageBox::warning(this, "Rename failed", "Check the destination name and directory permissions.");
        return;
    }
    panel->loadDirectory();
    panel->selectName(next);
    panel->tableView->setFocus();
}
