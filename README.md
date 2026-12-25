# AstroCraft

*[English version](README.en.md)*

L'astrophotographie de A à Z dans un seul logiciel libre, pensé pour les débutants :
**capturer → trier → empiler → embellir → partager**.

AstroCraft a son propre moteur : il n'a besoin ni de Siril, ni de PixInsight, ni d'aucun autre
logiciel d'astronomie. Tout se passe sur votre téléphone ou votre ordinateur, et vos fichiers
originaux ne sont jamais modifiés.

## Démarrer

| Votre appareil | Version à prendre |
|---|---|
| Téléphone ou tablette Android | [Application](#sur-un-téléphone-android) |
| Ordinateur Linux | [Application](#sur-un-ordinateur-linux) |
| Windows ou Mac | [Ancienne version, dans le navigateur](#ancienne-version-dans-le-navigateur), en attendant l'application |

Aucun fichier prêt à télécharger pour l'instant : chaque version se fabrique avec une commande.

Quatre façons de commencer : un dossier de photos FITS, les photos gardées dans un Seestar, un télescope à
piloter, ou le télescope simulé pour essayer sans matériel.

### Sur un téléphone Android

Le téléphone fait tout lui-même, dehors, sans ordinateur ni Internet : trier, empiler, embellir, exporter.

`sh packaging/android/build.sh` fabrique `dist/AstroCraft-…-android-arm64_v8a.apk`, pour Android 9 ou plus récent. Les
outils nécessaires sont dans [app/README.md](app/README.md). Copiez ce fichier sur le téléphone, ouvrez-le et permettez
l'installation.

- **Vos images** : les JPEG et PNG exportés vont dans la Galerie, album « AstroCraft » (Android 10 ou plus récent). Pour un
  TIFF, touchez la flèche de téléchargement.
- **Vos projets** sont gardés dans l'application : la désinstaller les efface, mais pas les images de la Galerie.
- **Durée** : sur un Galaxy S9 de 2018, empiler 90 photos de 61 Mpx prend environ 16 minutes. Des photos plus petites vont
  plus vite. Branchez le téléphone et laissez AstroCraft à l'écran pendant le calcul.
- **Place** : pour ces 90 photos, comptez 11 Go de photos et 2,5 Go de calculs.

### Sur un ordinateur Linux

`sh packaging/linux/build-qt.sh` fabrique `dist/AstroCraft-qt-….AppImage`, un seul fichier pour Linux 64 bits (x86) : Ubuntu
22.04, Debian 12, Fedora 35 ou plus récents. Il faut podman ou docker, et Qt ([app/README.md](app/README.md)). Le fichier
s'ouvre d'un double-clic ; au besoin, permettez d'abord son exécution dans ses propriétés. Vos projets sont dans le dossier
`AstroCraft` de votre dossier personnel.

## Ancienne version, dans le navigateur

> **Cette version, en Python, est remplacée par l'application et ne reçoit plus de nouveautés.** Elle sert encore sous Windows et
> Mac, en attendant l'application, et à vérifier les calculs. Sur Android et Linux, prenez l'application. Elle sera retirée
> quand l'application existera partout.

Elle s'utilise dans un navigateur. Il faut
[uv](https://docs.astral.sh/uv/getting-started/installation/), qui installe le reste.

```
uv run astrocraft
```

Le bouton ⏻, en haut à droite, ferme AstroCraft ; sinon, il se ferme de lui-même 3 minutes après le dernier onglet, sauf si
un calcul est en cours ou un télescope branché (ce choix se change avec le même bouton). Vos projets sont dans le dossier
`AstroCraft` de votre dossier personnel.

### Un seul fichier, sans rien installer (Linux)

`sh packaging/linux/build.sh` fabrique `dist/AstroCraft-….AppImage` (il faut podman ou docker). Ce fichier
se copie sur un autre ordinateur Linux 64 bits (x86) et s'ouvre d'un double-clic ; au besoin, permettez
d'abord son exécution dans ses propriétés.

### Un dossier, sans rien installer (Windows)

`powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1` fabrique
`dist\AstroCraft-…-windows-x86_64.zip`. Il faut uv, [Rust](https://rustup.rs) et les
[Build Tools de Visual Studio](https://visualstudio.microsoft.com/fr/downloads/) avec « Développement Desktop
en C++ ». Sur un autre ordinateur Windows 64 bits (x86), extrayez tout le fichier zip, puis ouvrez
`astrocraft.exe` dans le dossier `AstroCraft`. Le programme n'est pas signé : Windows peut afficher un
avertissement au premier lancement.

### Une app, sans rien installer (Mac)

`sh packaging/macos/build.sh` fabrique `dist/AstroCraft-…-macos-arm64.dmg`. Il faut uv,
[Rust](https://rustup.rs) et les outils de Xcode (`xcode-select --install`). Ouvrez ce fichier et glissez
AstroCraft dans Applications. L'app convient aux Mac de même processeur (Apple Silicon ou Intel) que celui
qui l'a fabriquée ; la version de macOS nécessaire s'affiche à la fabrication. Elle n'est pas signée par un
développeur reconnu d'Apple : sur un autre Mac, il faut l'autoriser une fois dans Réglages Système →
Confidentialité et sécurité. L'app n'a pas d'icône dans le Dock : tout se passe dans le navigateur.

## Ce que fait AstroCraft

- **Trier** : reconnaît photos, darks, flats et bias ; repère les photos floues, voilées ou bougées.
- **Corriger** : choisit les darks, flats et bias qui vont avec chaque photo, et explique pourquoi un
  fichier n'a pas servi. Répare les points chauds, les pixels
  morts et les colonnes mortes, les entoure sur la photo, et vous laisse refuser une correction.
- **Empiler** : aligne les étoiles (rotation et retournement au méridien compris) et rejette satellites
  et avions **pixel par pixel** : le reste de la photo est gardé. Chaque trace se vérifie et peut être refusée.
- Aplanit les lueurs irrégulières : un cercle protège votre nébuleuse, le reste du ciel est corrigé.
  En « Auto », il se règle sur les parties calmes du ciel, et prévient quand la nébuleuse a pu être touchée.
  La lueur enlevée se regarde à part, pour vérifier qu'aucun morceau de nébuleuse n'est parti avec elle.
- Cherche et télécharge des images publiques de vrais observatoires (Las Cumbres, Hubble, James Webb, DSS).
- Copie les photos gardées dans un Seestar par le Wi-Fi, sans câble ni rien effacer du télescope. Une copie coupée reprend
  où elle en était.
- Repère les nuages qui ne couvrent qu'une partie d'une photo, et ne retire que cette partie.
- **Embellir** : netteté optique, réduction du bruit et séparation des étoiles, palettes (Hubble,
  bicolore, naturelle, votre propre mélange), recadrage avec rotation.
- **Retirer les étoiles sans effacer la nébuleuse** : un catalogue (205 millions d'étoiles, tiré de Gaia) dit ce qui est une étoile et
  ce qui n'en est pas. Il se télécharge une seule fois, depuis les Réglages (1 Go), puis sert sans Internet. Sans lui, les étoiles sont reconnues à leur forme.
- **Revenir en arrière sans tout refaire** : chaque étape a son aperçu, et seules les étapes qui
  dépendent d'un réglage modifié sont recalculées.
- **Partager** : JPEG, PNG, TIFF 16 bits, ou fond d'écran (iPhone, ordinateur...). Chaque image contient sa **recette** : avec les photos
  brutes, elle permet de refaire l'image. Elle ne contient ni vos dossiers ni votre position.
  Mêmes photos et mêmes réglages : la même image au pixel près, essayé entre un PC sous Linux et deux téléphones Android. Le réglage
  « Vitesse d'abord », éteint au départ, y renonce pour affiner les étoiles plus vite sur un ordinateur.
  La version et le commit d'AstroCraft y sont aussi, dans le champ « Software » que montrent les autres logiciels.
- **Piloter un télescope** par Alpaca (ASCOM) ou INDI, avec protection contre le Soleil.

## Ce qui a été essayé, et ce qui ne l'a pas été

| | État |
|---|---|
| Photos de Seestar S50 et S30 Pro, Dwarf mini, Stellina, ASIAIR + ASI533, caméras mono | Essayées avec de vrais fichiers publics |
| Pilotage Alpaca et INDI | Simulateurs officiels. Sur un vrai télescope, un seul Seestar S50 Pro : branchement, photo d'essai, filtres et mise au point ; **le pointage et une séance sous le ciel n'ont jamais été essayés** |
| Copie des photos d'un Seestar | Un seul S50 Pro, sous Linux, avec des photos et des vidéos du Soleil. Les photos brutes d'un objet du ciel profond (dossier « _sub ») : faux télescope seulement |
| Retrait des étoiles par le catalogue | Cinq objets de vrais télescopes (M42, M31, NGC 5078, IC 4605, Sh2-124), sur ordinateur. Sur un seul téléphone (Galaxy S9) : téléchargement et Sh2-124. Jamais avec des photos de télescope intelligent |
| Windows | Tests et exécutable essayés sur un seul ordinateur (Windows 11, machine virtuelle), avec de vraies photos de caméras mono ; pas de télescope |
| Application native, Linux | Du dossier de photos à l'export, avec de vraies photos ; télescope simulé seulement. AppImage : ouverte sur Ubuntu 22.04 et Debian 12 en conteneur, et sous Wayland |
| Application native, Android | Un seul vrai téléphone, un Galaxy S9 (Android 10, 4 Go) : 90 photos de 61 Mpx, du dossier à la Galerie, dont 16 minutes d'empilement. Jamais avec un vrai télescope |
| Application native, Windows, macOS, iOS | Jamais construite |
| macOS | Tests et app essayés sur un seul Mac (Apple Silicon, macOS 27), avec de vraies photos de caméras mono ; ni télescope, ni Mac Intel |

Au premier essai sur un vrai télescope, restez à côté et gardez le bouton d'arrêt à portée de main.
**Ne pointez jamais un télescope vers le Soleil sans filtre solaire.**

## Participer

- [CONTRIBUTING.md](CONTRIBUTING.md) : signaler un défaut, raconter un essai. Les propositions de code ne sont pas encore acceptées.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) : comment le logiciel est construit, comment ajouter
  une langue, une palette, une étape ou un télescope.
- [docs/API.md](docs/API.md) : le contrat entre le serveur et l'interface.
- Pour signaler un défaut, donnez la version et le commit écrits au bas de l'accueil (sur un téléphone, au bas des
  Réglages). Le commit n'apparaît que dans un programme fabriqué, pas avec `uv run`.

```
uv run pytest
uv run ruff check .
```

## Licence

[AGPL-3.0 ou ultérieure](LICENSE) : vous pouvez utiliser, partager et modifier AstroCraft. Qui le distribue,
ou en offre une version modifiée comme service en ligne, doit en donner le code source sous la même licence.

L'application native montre, dans ses Réglages, sa licence et celles des logiciels qu'elle contient.

Le catalogue d'étoiles G18 n'est pas fourni avec AstroCraft : il est téléchargé à votre demande. Préparé par HNSKY, il vient des données de
Gaia (ESA/Gaia/DPAC), sous licence [CC BY-NC 3.0 IGO](https://www.cosmos.esa.int/web/gaia-users/license) : pas d'usage commercial.
