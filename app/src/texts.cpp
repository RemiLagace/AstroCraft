#include "texts.h"

#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QRegularExpression>

namespace {

const QString FALLBACK = QStringLiteral("en");

QJsonObject readJson(const QString &path)
{
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly))
        return {};
    return QJsonDocument::fromJson(file.readAll()).object();
}

/// Arrondi comme dans un navigateur : sur l'écriture décimale la plus courte, une demie s'éloigne de zéro.
QString rounded(double value, int digits)
{
    QString text = QString::number(qAbs(value), 'f', QLocale::FloatingPointShortest);
    const auto dot = text.indexOf(u'.');
    if (dot < 0 || text.size() - dot - 1 <= digits)
        return text;
    const bool up = text.at(dot + 1 + digits) >= u'5';
    text.truncate(dot + 1 + digits);
    for (auto i = text.size() - 1; up; --i) {
        if (i < 0) {
            text.prepend(u'1');
            break;
        }
        if (text.at(i) == u'.')
            continue;
        if (text.at(i) != u'9') {
            text[i] = QChar(text.at(i).unicode() + 1);
            break;
        }
        text[i] = u'0';
    }
    return text;
}

} // namespace

Texts::Texts(QObject *parent) : QObject(parent), m_formats(readJson(QStringLiteral(":/formats.json")).toVariantMap())
{
    const QDir folder(QStringLiteral(":/locales"));
    const auto files = folder.entryInfoList({ QStringLiteral("*.json") });
    for (const QFileInfo &file : files) {
        auto &table = m_tables[file.completeBaseName()];
        const QJsonObject all = readJson(file.filePath());
        for (auto it = all.begin(); it != all.end(); ++it)
            table.insert(it.key(), it.value().toString());
    }
    choose({});
}

QVariantList Texts::languages() const
{
    QVariantList out;
    QStringList codes = m_tables.keys();
    codes.sort();
    for (const QString &code : std::as_const(codes))
        out << QVariantMap { { QStringLiteral("code"), code },
                             { QStringLiteral("name"), m_tables[code].value(QStringLiteral("language.name"), code) } };
    return out;
}

QString Texts::closest(const QString &wanted, const QStringList &system) const
{
    const QStringList codes = m_tables.keys();
    for (const QString &name : { wanted, system.value(0) }) {
        const auto base = [](const QString &code) { return code.section(u'-', 0, 0).toLower(); };
        const auto exact = std::find_if(codes.begin(), codes.end(), [&](const QString &c) { return !c.compare(name, Qt::CaseInsensitive); });
        const auto close = std::find_if(codes.begin(), codes.end(), [&](const QString &c) { return base(c) == base(name); });
        if (exact != codes.end() || close != codes.end())
            return exact != codes.end() ? *exact : *close;
    }
    return FALLBACK;
}

void Texts::choose(const QString &wanted)
{
    const QString found = closest(wanted, QLocale::system().uiLanguages());
    if (found == m_language)
        return;
    m_language = found;
    m_locale = QLocale(found);
    emit languageChanged();
}

QString Texts::raw(const QString &key) const
{
    const auto &mine = m_tables[m_language];
    const auto it = mine.constFind(key);
    return it != mine.cend() ? *it : m_tables[FALLBACK].value(key);
}

bool Texts::has(const QString &key) const { return !raw(key).isNull(); }

QString Texts::shown(const QVariant &value) const
{
    switch (value.typeId()) {
    case QMetaType::Int:
    case QMetaType::LongLong:
        return number(value.toDouble());
    case QMetaType::Double:
        return number(value.toDouble(), 1);
    case QMetaType::QVariantList:
    case QMetaType::QStringList:
        return list(value.toStringList());
    default:
        return value.toString();
    }
}

QString Texts::text(const QString &key, const QVariantMap &params) const
{
    const QString found = raw(key);
    if (found.isNull()) {
        qWarning("missing translation: %s", qPrintable(key));
        return key;
    }
    static const QRegularExpression place(QStringLiteral("\\{(\\w+)\\}"));
    QString out;
    qsizetype from = 0;
    auto it = place.globalMatch(found);
    while (it.hasNext()) {
        const auto match = it.next();
        const auto param = params.constFind(match.captured(1));
        out += QStringView(found).mid(from, match.capturedStart() - from);
        out += param == params.cend() ? match.captured() : shown(*param);
        from = match.capturedEnd();
    }
    return out + QStringView(found).mid(from);
}

QString Texts::plural(const QString &key, double n, const QVariantMap &params) const
{
    // « one » : les nombres au singulier dans cette langue (0 et 1 en français, 1 en anglais)
    const QVariantMap mine = m_formats.value(m_language).toMap();
    const QVariantList ones = mine.value(QStringLiteral("one"), QVariantList { 1 }).toList();
    const QString one = key + QStringLiteral(".one");
    QVariantMap all { { QStringLiteral("n"), n == qint64(n) ? QVariant(qint64(n)) : QVariant(n) } };
    all.insert(params);
    return text(ones.contains(QVariant(n)) && has(one) ? one : key + QStringLiteral(".other"), all);
}

QString Texts::number(double value, int digits) const
{
    if (!qIsFinite(value))
        return QStringLiteral("–");
    const QString text = rounded(value, digits);
    QString fraction = text.section(u'.', 1);
    while (fraction.endsWith(u'0'))
        fraction.chop(1);
    const qlonglong whole = text.section(u'.', 0, 0).toLongLong();
    QString out = m_locale.toString(whole);
    if (!fraction.isEmpty())
        out += m_locale.decimalPoint() + fraction;
    const bool zero = whole == 0 && fraction.isEmpty();
    return value < 0 && !zero ? m_locale.negativeSign() + out : out;
}

QString Texts::percent(double part) const
{
    return format(QStringLiteral("percent"), QStringLiteral("%1%")).arg(number(part * 100));
}

QString Texts::list(const QStringList &items) const { return m_locale.createSeparatedList(items); }

QString Texts::format(const QString &name, const QString &fallback) const
{
    return m_formats.value(m_language).toMap().value(name, fallback).toString();
}

QString Texts::unit(double value, const QString &name, int digits) const
{
    // Une langue sans entrée dans formats.json garde les symboles internationaux
    const QString common = m_formats.value(QStringLiteral("*")).toMap().value(name).toString();
    return format(name, common).arg(number(value, digits));
}

QString Texts::date(const QVariant &value, bool withTime) const
{
    QDateTime when;
    if (value.typeId() == QMetaType::QString) {
        when = QDateTime::fromString(value.toString(), Qt::ISODateWithMs);
        if (when.timeSpec() == Qt::LocalTime)
            when.setTimeZone(QTimeZone::UTC);
    } else {
        when = QDateTime::fromMSecsSinceEpoch(qint64(value.toDouble() * 1000));
    }
    if (!when.isValid())
        return {};
    when = when.toLocalTime();
    const QString day = m_locale.toString(when.date(), format(withTime ? QStringLiteral("day") : QStringLiteral("longday"),
                                                              withTime ? QStringLiteral("d MMM yyyy") : QStringLiteral("d MMMM yyyy")));
    return withTime ? day + QStringLiteral(", ") + m_locale.toString(when.time(), QLocale::ShortFormat) : day;
}

QString Texts::clock(double msecs) const
{
    return m_locale.toString(QDateTime::fromMSecsSinceEpoch(qint64(msecs)).time(), QLocale::ShortFormat);
}

QString Texts::license(const QString &name) const
{
    QFile file(QStringLiteral(":/licenses/") + name);
    if (file.open(QIODevice::ReadOnly))
        return QString::fromUtf8(file.readAll());
    qWarning("missing license: %s", qPrintable(name));
    return {};
}
