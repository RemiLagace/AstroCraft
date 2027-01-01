// Moteur factice : assez de réponses pour ouvrir chaque écran et tester la logique, sans calcul.
// `fake/log` rend les demandes reçues, `fake/job` choisit la tâche en cours, `fake/follow` le suivi ; l'aperçu dure 60 ms pour vérifier que seule la dernière compte.
#include <astrocraft.h>

#include <QBuffer>
#include <QImage>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMutex>
#include <QPainter>
#include <QRegularExpression>
#include <QThread>
#include <QUrl>
#include <QUrlQuery>

#include <cmath>

using namespace Qt::StringLiterals;

namespace {

struct Answer {
    int status = 200;
    QByteArray type = "application/json";
    QByteArray data;
    QByteArray headers = "{}";
};

struct Held { // la réponse et ce qu'elle désigne
    AcReply reply;
    Answer answer;
};

QMutex lock;
QJsonArray requests;
QJsonObject settings;
QJsonObject project;
QJsonObject job;
QJsonObject follow;

QJsonValue json(const char *text) { return QJsonDocument::fromJson(QByteArray("[") + text + "]").array().first(); }

Answer text(const QJsonValue &value)
{
    if (value.isArray())
        return { .data = QJsonDocument(value.toArray()).toJson(QJsonDocument::Compact) };
    return { .data = value.isNull() ? QByteArray("null") : QJsonDocument(value.toObject()).toJson(QJsonDocument::Compact) };
}

Answer failure(int status, const QString &code)
{
    Answer out = text(QJsonObject { { u"error"_s, QJsonObject { { u"code"_s, code }, { u"params"_s, QJsonObject() } } } });
    out.status = status;
    return out;
}

QByteArray png(int width, int height, int hue)
{
    QImage image(width, height, QImage::Format_RGB32);
    image.fill(QColor::fromHsv(hue % 360, 90, 50));
    QPainter paint(&image);
    paint.setPen(Qt::white);
    for (int i = 0; i < 60; ++i)
        paint.drawPoint((i * 7919) % width, (i * 104729) % height);
    paint.end();
    QByteArray out;
    QBuffer buffer(&out);
    buffer.open(QIODevice::WriteOnly);
    image.save(&buffer, "PNG");
    return out;
}

Answer picture(int width, int height, int hue) { return { .type = "image/png", .data = png(width, height, hue) }; }

QString inlined(int hue) { return u"data:image/png;base64,"_s + QString::fromLatin1(png(120, 80, hue).toBase64()); }

void begin()
{
    requests = {};
    settings = json(R"({"language": null, "night": false, "latitude": 45.51, "longitude": -73.57,
        "indi_host": "localhost", "indi_port": 7624, "auto_quit": true, "fast": false, "experimental": false, "backup_photos": false})").toObject();
    job = {};
    follow = {};
    project = json(R"({"id": "essai", "name": "Essai", "path": "/projets/essai", "folders": ["/photos"], "credits": [],
        "picky": "normal", "rejection": "normal", "pixels": {"dead": true, "isolated": true, "keep": []},
        "trails": {"mask": true, "keep": []}, "clouds": {"mask": true, "keep": []},
        "recipe": {"brightness": 60, "palette": "HOO"}, "ignored": {}, "wanted": null,
        "counts": {"light": 4, "dark": 0, "flat": 0, "bias": 0, "stacked": 0, "kept": 4},
        "filters": [{"filter": "Ha", "count": 2, "kept": 2, "exposure": 360}, {"filter": "OIII", "count": 2, "kept": 2, "exposure": 360}],
        "built": [{"filter": "Ha", "count": 2, "exposure": 360, "margin": 0, "coverage": 0.98, "trails": 0},
                  {"filter": "OIII", "count": 2, "exposure": 360, "margin": 0, "coverage": 0.97, "trails": 0}],
        "heavy": {"ready": true, "error": null, "skipped": {}, "reference": "a.fit", "filters": [
            {"filter": "Ha", "count": 2, "calibration": {"state": "none", "dark": 0, "flat": 0, "bias": 0, "notes": []}, "stack": true, "optics": true, "starless": true},
            {"filter": "OIII", "count": 2, "calibration": {"state": "none", "dark": 0, "flat": 0, "bias": 0, "notes": []}, "stack": true, "optics": true, "starless": true}]},
        "palettes": ["HOO", "CUSTOM", "MONO"], "mix": {"Ha": [1, 0, 0], "OIII": [0, 0.5, 1]}, "mixes": {"HOO": {"Ha": [1, 0, 0], "OIII": [0, 1, 1]}},
        "steps": [{"id": "crop", "can_skip": false, "params": {"autocrop": [0, 1, 1], "mirror": [0, 1, 0], "angle": [-180, 180, 0],
                "crop_left": [0, 45, 0], "crop_right": [0, 45, 0], "crop_top": [0, 45, 0], "crop_bottom": [0, 45, 0]}},
            {"id": "gradient", "can_skip": true, "params": {"gradient": [0, 5, 5], "zones": null}},
            {"id": "palette", "can_skip": false, "params": {}},
            {"id": "light", "can_skip": false, "params": {"brightness": [0, 100, 50], "core": [0, 100, 50]}},
            {"id": "denoise", "can_skip": true, "params": {"denoise": [0, 100, 50]}},
            {"id": "colour", "can_skip": true, "params": {"saturation": [0, 100, 55], "red": [-100, 100, 0]}},
            {"id": "tone", "can_skip": true, "params": {"contrast": [0, 100, 35]}},
            {"id": "stars", "can_skip": true, "params": {"stars": [0, 100, 70]}}],
        "styles": {"natural": {"brightness": 50, "core": 50, "saturation": 55}, "vivid": {"brightness": 60, "core": 50, "saturation": 80}}})").toObject();
}

QJsonArray frames()
{
    QJsonArray out;
    for (int i = 0; i < 4; ++i)
        out << QJsonObject { { u"id"_s, QString::number(i) }, { u"name"_s, u"Light_%1.fit"_s.arg(i) }, { u"kind"_s, u"light"_s },
                             { u"filter"_s, i < 2 ? u"Ha"_s : u"OIII"_s }, { u"exposure"_s, 180 }, { u"date"_s, u"2026-08-18T22:36:56"_s },
                             { u"object"_s, u"M 42"_s }, { u"width"_s, 3000 }, { u"height"_s, 2000 }, { u"measure"_s, QJsonValue() },
                             { u"problems"_s, QJsonArray() }, { u"keep"_s, true }, { u"manual"_s, false } };
    return out;
}

/// Au-dessus : `lock` est tenu. L'attente de l'aperçu se fait sans lui.
Answer route(const QString &method, const QString &path, const QUrlQuery &query, const QJsonObject &body)
{
    if (path == "info"_L1)
        return text(json(R"({"version": "0", "commit": null, "locales": [], "home": "/projets", "quit": true, "auto_quit": false})"));
    if (path == "settings"_L1) {
        for (auto it = body.begin(); it != body.end(); ++it)
            settings[it.key()] = it.value();
        return text(settings);
    }
    if (path == "job"_L1)
        return text(job.isEmpty() ? QJsonValue() : QJsonValue(job));
    if (path == "catalogue"_L1 && method == "GET"_L1)
        return text(json(R"({"ready": false, "bytes": 992590889, "received": 0, "method": "shape"})"));
    if (path == "rig"_L1)
        return text(json(R"({"connected": false, "driver": null, "session": null, "error": null})"));
    if (path == "projects"_L1 && method == "GET"_L1)
        return text(json(R"([{"id": "essai", "name": "Essai", "created": 1786000000, "stacked": true}])"));
    if (path == "projects"_L1) { // un nouveau projet, encore vide
        QJsonObject fresh = project;
        fresh[u"id"_s] = u"neuf"_s;
        fresh[u"name"_s] = body[u"name"_s];
        return text(fresh);
    }
    if (path == "browse"_L1)
        return text(json(R"({"path": "/photos", "parent": null, "folders": [{"name": "M42", "path": "/photos/M42"}, {"name": "M51", "path": "/photos/M51"}], "fits": 4, "shortcuts": [], "mount_first": false})"));
    if (path == "archives/sources"_L1)
        return text(json(R"({"sources": [], "suggestions": [], "per_filter": 12, "max_per_filter": 100})"));
    if (path == "gallery"_L1)
        return text(json(R"({"host": "192.168.1.20", "sets": [
            {"id": "a", "name": "M 31", "date": "2026-12-20T03:12:00Z", "preview": true, "kinds": [
                {"name": "stacked", "count": 1, "bytes": 50000000, "chosen": true}, {"name": "photos", "count": 240, "bytes": 4000000000, "chosen": true},
                {"name": "pictures", "count": 1, "bytes": 900000, "chosen": true}]},
            {"id": "b", "name": "Solar_photo", "date": "2026-12-23T15:52:35Z", "preview": false, "kinds": [
                {"name": "photos", "count": 1, "bytes": 12447360, "chosen": true}, {"name": "videos", "count": 5, "bytes": 91000000, "chosen": false}]}]})"));
    if (path.startsWith("gallery/preview/"_L1))
        return picture(400, 300, 20);

    if (path == "follow"_L1)
        return text(follow.isEmpty() ? QJsonValue() : QJsonValue(follow));
    if (path == "follow/stop"_L1) {
        follow = {};
        return text(QJsonValue());
    }

    const QString mine = u"projects/essai"_s;
    if (!path.startsWith(mine))
        return failure(404, u"not_found"_s);
    const QString rest = path.mid(mine.size());
    if (rest.isEmpty() || rest == "/frames"_L1) {
        if (rest.isEmpty() && method == "PATCH"_L1)
            for (auto it = body.begin(); it != body.end(); ++it)
                project[it.key()] = it.value();
        return rest.isEmpty() || method == "POST"_L1 ? text(project) : text(frames());
    }
    if (rest == "/follow"_L1)
        return text(follow = json(R"({"project": "essai", "set": "a", "name": "M 31", "state": "waiting", "received": 0, "total": 0, "error": null})").toObject());
    if (rest == "/follow/stack"_L1)
        return text(job = json(R"({"id": "9", "kind": "follow", "project": "essai", "state": "running", "progress": 0.4,
            "step": {"code": "stack.stack", "params": {"filter": "Ha", "count": 41}}, "error": null, "result": null})").toObject());
    if (rest == "/contents"_L1)
        return text(json(R"({"path": "/projets/essai", "bytes": 2100000000, "photos": 12, "exports": 1, "users": ["Voisin"]})"));
    if (rest == "/close"_L1) // ce dossier n'existe pas : la corbeille le refuse, rien de vrai n'y va jamais
        return text(json(R"({"path": "/projets/essai"})"));
    if (rest == "/preview"_L1 || rest == "/loupe"_L1) {
        const double brightness = body[u"recipe"_s][u"brightness"_s].toDouble();
        if (brightness < 0)
            return failure(400, u"invalid"_s);
        Answer out = picture(600, 400, int(brightness) * 3);
        out.headers = R"({"X-Size": "3000,2000", "X-Place": "1,0,0,0,1,0,1", "X-Computed": "light, stars", "X-Ms": "12"})";
        QStringList bars; // un ciel sombre, un objet, et du blanc si le contraste est fort
        for (int i = 0; i < 64; ++i)
            bars << QString::number(i < 62 ? int(900000 * std::exp(-i / 4.0)) : body[u"recipe"_s][u"contrast"_s].toDouble() > 80 ? 9000 : 0);
        out.headers.replace("}", R"(, "X-Histogram": ")" + bars.join(u',').toLatin1() + "\"}");
        if (body[u"recipe"_s][u"gradient"_s].toInt() == 5)
            out.headers.replace("}", R"(, "X-Auto": "1,0.3,0.6,0.2"})");
        return out;
    }
    if (rest == "/steps"_L1 || rest == "/palettes"_L1) {
        const QStringList ids = rest == "/steps"_L1
            ? QStringList { u"stack"_s, u"optics"_s, u"starless"_s, u"crop"_s, u"gradient"_s, u"palette"_s, u"light"_s, u"denoise"_s, u"colour"_s, u"tone"_s, u"stars"_s }
            : QStringList { u"HOO"_s, u"CUSTOM"_s, u"MONO"_s };
        QJsonArray out;
        for (const QString &id : ids)
            out << QJsonObject { { u"id"_s, id }, { u"image"_s, inlined(int(out.size()) * 40) } };
        const double contrast = body[u"recipe"_s][u"contrast"_s].toDouble();
        const double core = body[u"recipe"_s][u"core"_s].toDouble();
        for (qsizetype i = 0; rest == "/steps"_L1 && core < 20 && i < out.size(); ++i) // un cœur mal protégé
            if (out[i][u"id"_s] == "light"_L1)
                out[i] = QJsonObject { { u"id"_s, u"light"_s }, { u"image"_s, out[i][u"image"_s] }, { u"burnt"_s, u"core"_s } };
        for (qsizetype i = 0; rest == "/steps"_L1 && core >= 20 && contrast > 80 && i < out.size(); ++i) // un contraste fort brûle l'objet
            if (out[i][u"id"_s] == "tone"_L1)
                out[i] = QJsonObject { { u"id"_s, u"tone"_s }, { u"image"_s, out[i][u"image"_s] }, { u"burnt"_s, u"contrast"_s } };
        return text(out);
    }
    if (rest == "/exports"_L1) // ces fichiers n'existent pas : la corbeille les refuse
        return text(json(R"([{"kind": "share", "name": "essai-1-web.jpg", "path": "/projets/essai/exports/essai-1-web.jpg", "size": 1558745, "date": 1798300000},
            {"kind": "recipe", "name": "essai-1.json", "path": "/projets/essai/exports/essai-1.json", "size": 27225, "date": 1798300000}])"));
    if (rest.endsWith("/image"_L1))
        return picture(query.queryItemValue(u"width"_s).toInt(), 260, 210);
    return failure(404, u"not_found"_s);
}

Answer handle(const QString &method, const QUrl &url, const QByteArray &body)
{
    const QString path = url.path().mid(int(sizeof("/api/")) - 1);
    if (path == "fake/reset"_L1) {
        const QMutexLocker held(&lock);
        begin();
        return text(QJsonArray());
    }
    if (path.endsWith("/preview"_L1))
        QThread::msleep(60);
    const QMutexLocker held(&lock);
    if (path == "fake/log"_L1)
        return text(requests);
    const QJsonObject sent = QJsonDocument::fromJson(body).object();
    if (path == "fake/job"_L1)
        return text(job = sent);
    if (path == "fake/follow"_L1)
        return text(follow = sent);
    requests << QJsonObject { { u"method"_s, method }, { u"path"_s, path }, { u"body"_s, sent } };
    return route(method, path, QUrlQuery(url), sent);
}

} // namespace

void ac_start(const char *, const char *)
{
    const QMutexLocker held(&lock);
    begin();
}

AcReply *ac_request(const char *method, const char *path, const uint8_t *body, size_t size)
{
    auto *held = new Held;
    held->answer = handle(QString::fromLatin1(method), QUrl(QString::fromUtf8(path)), QByteArray(reinterpret_cast<const char *>(body), qsizetype(size)));
    const Answer &a = held->answer;
    held->reply = { a.status, a.type.constData(), reinterpret_cast<const uint8_t *>(a.data.constData()), size_t(a.data.size()), a.headers.constData() };
    return &held->reply;
}

void ac_free(AcReply *reply) { delete reinterpret_cast<Held *>(reply); }

void ac_stop(void) { }
