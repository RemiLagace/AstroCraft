// Textes de l'interface, lus dans les fichiers de langue (app/locales/).
#pragma once

#include <QHash>
#include <QLocale>
#include <QObject>
#include <QVariant>
#include <QtQmlIntegration>

class Texts : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QString language READ language NOTIFY languageChanged)
    Q_PROPERTY(QVariantList languages READ languages CONSTANT) // [{code, name}]
public:
    explicit Texts(QObject *parent = nullptr);

    QString language() const { return m_language; }
    QVariantList languages() const;

    /// Langue réglée, sinon celle du système, sinon l'anglais.
    Q_INVOKABLE void choose(const QString &wanted);
    /// Parmi nos langues. `system` : celles du système. Seule la première compte : c'est la sienne, les autres sont de secours.
    Q_INVOKABLE QString closest(const QString &wanted, const QStringList &system) const;

    Q_INVOKABLE bool has(const QString &key) const;
    Q_INVOKABLE QString text(const QString &key, const QVariantMap &params = {}) const;
    /// Pluriel : clé.one ou clé.other, avec {n}.
    Q_INVOKABLE QString plural(const QString &key, double n, const QVariantMap &params = {}) const;

    Q_INVOKABLE QString number(double value, int digits = 0) const;
    Q_INVOKABLE QString percent(double part) const;
    Q_INVOKABLE QString list(const QStringList &items) const;
    /// `name` : second, minute, hour, kilobyte, megabyte, gigabyte.
    Q_INVOKABLE QString unit(double value, const QString &name, int digits = 0) const;
    /// Secondes Unix, ou texte ISO (en temps universel s'il ne dit rien).
    Q_INVOKABLE QString date(const QVariant &value, bool withTime = true) const;
    Q_INVOKABLE QString clock(double msecs) const;
    /// Fichier de app/licenses/ gardé dans le programme : la liste, ou un texte de licence.
    Q_INVOKABLE QString license(const QString &name) const;

signals:
    void languageChanged();

private:
    QString raw(const QString &key) const;
    QString shown(const QVariant &value) const;
    QString format(const QString &name, const QString &fallback) const;

    QHash<QString, QHash<QString, QString>> m_tables;
    QVariantMap m_formats; // façons d'écrire de chaque langue : unités, dates, pluriel
    QString m_language;
    QLocale m_locale;
};
