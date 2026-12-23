import QtQuick

// Image du moteur, rougie la nuit, avec son texte de remplacement.
Picture {
    property string alt

    night: Theme.night
    Accessible.role: Accessible.Graphic
    Accessible.name: alt
    Accessible.ignored: alt === ""
}
