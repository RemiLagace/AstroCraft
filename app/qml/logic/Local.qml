pragma Singleton
import QtCore

// Petits choix propres à cet appareil.
Settings {
    category: "interface"
    property string folder: "" // dernier dossier de photos choisi
    property string driver: "alpaca"
    property string alpacaHost: ""
    property int alpacaPort: 32323
    property string galleryHost: "" // télescope dont on copie les photos, si son adresse a été inscrite à la main
    property string session: "" // projet d'une séance dont les photos ne sont pas encore triées
    property int width: 1280
    property int height: 820
    property bool maximized: false
}
