#include "device.h"
#include "trash.h"

#include <QGuiApplication>

#include <algorithm>
#include <memory>

#ifdef Q_OS_ANDROID
#include <QJniEnvironment>
#include <QJniObject>
#include <QCoreApplication>

namespace {
constexpr int KeepScreenOn = 128; // WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
const char ReadStorage[] = "android.permission.READ_EXTERNAL_STORAGE";

QJniObject activity()
{
    return QNativeInterface::QAndroidApplication::context();
}

/// Android 11 ou plus : lire des FITS dans un dossier demande « Accès à tous les fichiers ».
bool recent()
{
    return QNativeInterface::QAndroidApplication::sdkVersion() >= 30;
}

bool allowed()
{
    if (recent())
        return QJniObject::callStaticMethod<jboolean>("android/os/Environment", "isExternalStorageManager");
    const QJniObject name = QJniObject::fromString(QLatin1String(ReadStorage));
    return activity().callMethod<jint>("checkSelfPermission", "(Ljava/lang/String;)I", name.object<jstring>()) == 0;
}

void ask()
{
    if (!recent()) {
        QJniEnvironment env;
        const QJniObject name = QJniObject::fromString(QLatin1String(ReadStorage));
        const QJniObject list = QJniObject::fromLocalRef(
            env->NewObjectArray(1, env.findClass("java/lang/String"), name.object<jstring>()));
        activity().callMethod<void>("requestPermissions", "([Ljava/lang/String;I)V", list.object<jobjectArray>(), jint(1));
        return;
    }
    const QString package = activity().callObjectMethod("getPackageName", "()Ljava/lang/String;").toString();
    const QJniObject address = QJniObject::callStaticObjectMethod(
        "android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;",
        QJniObject::fromString(QStringLiteral("package:") + package).object<jstring>());
    const QJniObject page = QJniObject::fromString(QStringLiteral("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION"));
    const QJniObject intent("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", page.object<jstring>(),
                            address.object());
    activity().callMethod<void>("startActivity", "(Landroid/content/Intent;)V", intent.object());
}

bool albums()
{
    return QNativeInterface::QAndroidApplication::sdkVersion() >= 29;
}

bool addToAlbum(const QString &image)
{
    const QString type = image.endsWith(QLatin1String(".png"), Qt::CaseInsensitive) ? QStringLiteral("image/png") : QStringLiteral("image/jpeg");
    return QJniObject::callStaticMethod<jboolean>(
        "io/github/remilagace/astrocraft/Album", "add", "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Z",
        activity().object(), QJniObject::fromString(image).object<jstring>(), QJniObject::fromString(type).object<jstring>());
}

void keepScreenOn(bool on)
{
    QNativeInterface::QAndroidApplication::runOnAndroidMainThread([on] {
        const QJniObject window = activity().callObjectMethod("getWindow", "()Landroid/view/Window;");
        window.callMethod<void>(on ? "addFlags" : "clearFlags", "(I)V", jint(KeepScreenOn));
    });
}
}
#else
#ifdef Q_OS_IOS
void iosKeepScreenOn(bool on); // device_ios.mm
bool iosShare(const QString &path);
#endif
namespace {
bool allowed() { return true; }
void ask() { }
bool albums() { return false; }
bool addToAlbum(const QString &) { return false; }
#ifdef Q_OS_IOS
void keepScreenOn(bool on) { iosKeepScreenOn(on); }
#else
void keepScreenOn(bool) { }
#endif
bool recent() { return true; }
}
#endif

Device::Device(QObject *parent) : QObject(parent), m_canRead(allowed())
{
    // La réponse se donne hors de l'application : on regarde de nouveau au retour
    connect(qGuiApp, &QGuiApplication::applicationStateChanged, this, &Device::look);
    QAccessible::installActivationObserver(this);
}

Device::~Device()
{
    QAccessible::removeActivationObserver(this);
}

void Device::accessibilityActiveChanged(bool active)
{
    // Le système peut l'annoncer d'un autre fil que celui de l'interface
    QMetaObject::invokeMethod(this, [this, active] {
        if (active == m_reader)
            return;
        m_reader = active;
        emit readerChanged();
    });
}

bool Device::behindBars() const
{
    return recent(); // même version d'Android que pour l'accès aux fichiers
}

void Device::look()
{
    const bool now = allowed();
    if (now == m_canRead)
        return;
    m_canRead = now;
    emit canReadChanged();
}

void Device::askToRead()
{
    ask();
}

bool Device::hasAlbum() const
{
    return albums();
}

void Device::addToAlbum(const QStringList &images)
{
    const auto saved = std::make_shared<bool>(false);
    m_courier.run(m_pool, this, false, [images, saved] { *saved = std::all_of(images.begin(), images.end(), ::addToAlbum); },
                  [this, saved] { emit albumDone(*saved); });
}

void Device::setAwake(bool awake)
{
    if (awake == m_awake)
        return;
    m_awake = awake;
    keepScreenOn(awake);
    emit awakeChanged();
}

bool Device::hasTrash() const
{
#if defined(Q_OS_ANDROID) || defined(Q_OS_IOS)
    return false;
#else
    return true;
#endif
}

bool Device::canShare() const
{
#ifdef Q_OS_IOS
    return true;
#else
    return false;
#endif
}

bool Device::share([[maybe_unused]] const QString &path) const
{
#ifdef Q_OS_IOS
    return iosShare(path);
#else
    return false;
#endif
}

bool Device::moveToTrash(const QString &path) const { return hasTrash() && moveToSystemTrash(path); }

void Device::restoreLeftovers(const QString &folder) const { ::restoreLeftovers(folder); }
