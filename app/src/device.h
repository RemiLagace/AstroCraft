// Ce qui change d'un appareil à l'autre : lire les photos, remplir la Galerie, rester éveillé, la corbeille, et le lecteur d'écran.
#pragma once

#include "courier.h"

#include <QAccessible>
#include <QObject>
#include <QThreadPool>
#include <QtQmlIntegration>

class Device : public QObject, private QAccessible::ActivationObserver {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    /// Vrai si l'application a le droit de lire les photos de l'appareil. Toujours vrai sur un ordinateur.
    Q_PROPERTY(bool canRead READ canRead NOTIFY canReadChanged)
    /// Faux sur Android 10 et moins : la fenêtre s'arrête déjà aux barres du système.
    Q_PROPERTY(bool behindBars READ behindBars CONSTANT)
    /// Vrai si les images peuvent aller dans la Galerie : Android 10 ou plus.
    Q_PROPERTY(bool hasAlbum READ hasAlbum CONSTANT)
    /// Vrai si l'appareil a une corbeille : un ordinateur, pas un téléphone.
    Q_PROPERTY(bool hasTrash READ hasTrash CONSTANT)
    /// Vrai si une image sort de l'application par la feuille de partage du système : iOS.
    Q_PROPERTY(bool canShare READ canShare CONSTANT)
    /// Vrai si un lecteur d'écran (TalkBack, VoiceOver, Orca...) lit l'application. Il ne sait pas balayer une ligne.
    Q_PROPERTY(bool reader READ reader NOTIFY readerChanged)
    /// Garde l'écran allumé : Android arrête les calculs d'une application qui n'est plus visible.
    Q_PROPERTY(bool awake READ awake WRITE setAwake NOTIFY awakeChanged)
public:
    explicit Device(QObject *parent = nullptr);
    ~Device() override;

    bool canRead() const { return m_canRead; }
    bool behindBars() const;
    bool hasAlbum() const;
    bool hasTrash() const;
    bool canShare() const;
    bool reader() const { return m_reader; }
    bool awake() const { return m_awake; }
    void setAwake(bool awake);
    /// Ouvre la question du système. La réponse change `canRead`.
    Q_INVOKABLE void askToRead();
    /// Copie des images dans l'album « AstroCraft », puis `albumDone`.
    Q_INVOKABLE void addToAlbum(const QStringList &images);
    /// Ouvre la feuille de partage pour ce fichier.
    Q_INVOKABLE bool share(const QString &path) const;
    /// Met un fichier ou un dossier à la corbeille. Faux si le système refuse : rien n'est alors supprimé.
    Q_INVOKABLE bool moveToTrash(const QString &path) const;
    /// Remet en place les fichiers de ce dossier dont la mise à la corbeille a été interrompue.
    Q_INVOKABLE void restoreLeftovers(const QString &folder) const;

signals:
    void canReadChanged();
    void readerChanged();
    void awakeChanged();
    void albumDone(bool saved);

private:
    void accessibilityActiveChanged(bool active) override;
    void look();
    bool m_canRead = true;
    bool m_awake = false;
    bool m_reader = QAccessible::isActive();
    Courier m_courier;
    QThreadPool m_pool; // après `m_courier` : détruit, donc terminé, avant lui
};
