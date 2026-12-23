#include "device.h"

#include <QGuiApplication>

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

void keepScreenOn(bool on)
{
    QNativeInterface::QAndroidApplication::runOnAndroidMainThread([on] {
        const QJniObject window = activity().callObjectMethod("getWindow", "()Landroid/view/Window;");
        window.callMethod<void>(on ? "addFlags" : "clearFlags", "(I)V", jint(KeepScreenOn));
    });
}
}
#else
namespace {
bool allowed() { return true; }
void ask() { }
void keepScreenOn(bool) { }
bool recent() { return true; }
}
#endif

Device::Device(QObject *parent) : QObject(parent), m_canRead(allowed())
{
    // La réponse se donne hors de l'application : on regarde de nouveau au retour
    connect(qGuiApp, &QGuiApplication::applicationStateChanged, this, &Device::look);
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

void Device::setAwake(bool awake)
{
    if (awake == m_awake)
        return;
    m_awake = awake;
    keepScreenOn(awake);
    emit awakeChanged();
}
