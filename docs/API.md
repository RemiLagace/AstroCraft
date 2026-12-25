# API locale d'AstroCraft

Serveur HTTP sur `127.0.0.1` seulement, JSON partout. Le serveur n'envoie **jamais de phrase** :
des codes et des paramètres, traduits par l'interface (`astrocraft/web/locales/<langue>.json`).

Erreur : statut 4xx, corps `{"error": {"code": "disk_full", "params": {"need": 12, "free": 3}}}`.
Clé de traduction : `err.<code>`, avec `{need}` et `{free}` remplacés.
Toute requête autre que GET exige `Content-Type: application/json` (sauf `/api/recipes/open`,
qui reçoit le fichier brut avec `application/octet-stream`).

## Sans réseau : le moteur Rust
L'application native appelle les mêmes routes dans le programme lui-même (`rust/bridge/include/astrocraft.h`) :
`ac_start(home, locales)` une fois, puis `ac_request("GET", "/api/projects", corps, taille)` autant de fois à la
fois qu'on veut, hors du fil de l'interface ; `ac_free` rend chaque réponse, `ac_stop` annule la tâche et débranche
le télescope. Statut, type et en-têtes sont les mêmes. Différences : pas de `/api/presence` ni de `/api/quit` (la
fenêtre se ferme), `quit` et `auto_quit` valent `false` dans `/api/info`, et un champ refusé donne 400 au lieu de 422.

## Général
- `GET /api/info` → `{version, commit, locales: [{code, name}], home, quit}` ; `commit` = commit git de l'exécutable (`-dirty` : dossier modifié), `null` si inconnu ; `quit` = le bouton Quitter est possible ; `name` = clé `language.name` du fichier.
- `GET /api/presence` : flux d'événements vide, gardé ouvert par la page. Lancé avec son navigateur, AstroCraft
  se ferme 3 minutes après la dernière page, sauf tâche, télescope réel ou réglage
  `auto_quit` à `false` (`presence.py`). `auto_quit` dans `/api/info` : cette fermeture est possible.
- `POST /api/quit` : annule la tâche en cours, déconnecte le télescope et ferme le programme.
- `GET /api/settings`, `PUT /api/settings` : `{language, night, latitude, longitude, indi_host, indi_port, auto_quit, star_method, fast}`
  (`null` = non réglé). PUT partiel accepté, renvoie l'objet complet.
- `GET /api/browse?path=` → `{path, parent, folders: [{name, path}], fits, shortcuts: [{code, path, name?}], mount_first}`
  (`fits` = nombre de FITS directement dans le dossier ; codes de raccourci : `home, pictures, downloads, captures`,
  et `drive` pour chaque clé USB ou autre disque, avec son nom dans `name` ; `mount_first` : ici, une clé doit d'abord être ouverte dans le
  gestionnaire de fichiers pour apparaître).
- `GET /api/job` → tâche courante ou `null` :
  `{id, kind, project, state: running|done|error|cancelled, progress: 0..1, step: {code, params}, error, result}`.
  `kind` : `scan | build | export | archives | gallery | catalogue`. `POST /api/job/cancel`.
  Codes de `step` : `starting, scan.read{done,total}, scan.measure{done,total}, archive.download{done,total,size}, archive.prepare{filter}, stack.calibrate{filter},
  stack.stars{done,total}, stack.stack{filter,count}, stars.locate, stars.optics{filter}, stars.remove{filter}, catalogue.download{size,total,left} (Mo ; `left` = secondes restantes ou `null`), catalogue.check, develop.prepare (moteur Rust),
  export.render, export.write{format}`.
  Une seule tâche à la fois (`busy` sinon).

## Projets
- `GET /api/projects` → `[{id, name, created, stacked}]` ; `POST /api/projects {name}` → projet.
- `GET /api/projects/{id}` → état complet :
  ```
  {id, name, path, folders, credits: [mentions à citer], picky, rejection, recipe, built: [{filter, count, exposure, margin, coverage, trails, stars}],
   ignored: {unreadable, work, other_format},
   wanted: null | {total, found, missing: [noms]},          # recette importée
   counts: {light, dark, flat, bias, stacked, kept},
   filters: [{filter, count, kept, exposure}],              # exposure = secondes gardées
   heavy: {ready, filters: [{filter, count, calibration, stack, optics, starless}], error, skipped, reference},
   palettes: ["SHO", ...], steps: [{id, can_skip, params: {nom: [min, max, défaut]}}], styles: {nom: {...}}}
  ```
  `heavy.filters[].stack/optics/starless` = booléens « déjà calculé, sera réutilisé ».
  `heavy.ready` faux ⇒ les étapes lourdes doivent être recalculées (bouton « Mettre à jour »).
- `PATCH /api/projects/{id}` `{name?, picky?: tolerant|normal|strict, rejection?: soft|normal|strong, recipe?}` → état complet.
- `POST /api/projects/{id}/folders {path}` : ajoute un dossier et lance la tâche `scan`. `{path: null}` relit les dossiers.
  `DELETE /api/projects/{id}/folders {path}` : retire un dossier de la liste (ne touche pas aux fichiers).

## Archives publiques
Rien n'est demandé à Internet sans un geste de l'utilisateur ; seuls l'objet et les critères partent.
- `GET /api/archives/sources` → `{sources: [{id: lco|jwst|hst|sky, kind, license, url}],
  suggestions: [{id, name: {fr, en}}], per_filter, max_per_filter}`.
- `GET /api/archives/search?q=M51&source=lco` → `{target: {name, ra, dec, size}, sets: [...]}` (de 1 à 60 s ;
  une demande par source, en parallèle). `q` : nom, `202.47 47.2` (degrés) ou `13:29:52 +47:11:43`.
  Un ensemble = des fichiers qui vont ensemble :
  ```
  {id, source, kind: exposures|finished, title, place?, telescope, instrument, date, date_end, field,
   filters: [{name, original, wavelength, count, exposure, bytes, chosen}],  # bytes = PAR fichier
   files, bytes, preview: bool, credit, license}                             # bytes null = inconnu
  ```
  `exposures` = photos calibrées à empiler ; `finished` = image déjà empilée. `chosen` = coché d'emblée.
- `GET /api/archives/preview/{id}` → JPEG ; seulement l'`id` d'un ensemble trouvé (`archive_expired` sinon).
- `POST /api/projects/{id}/archives {set, filters?: [noms], per_filter?: 12}` : tâche `archives`. Télécharge dans
  `<projet>/telechargements/<ensemble>/`, ajoute ce dossier et la mention `credits`, puis lit les photos
  comme `POST folders`. Résultat : `{files, failed, folder, frames}`. Annulée, elle ne laisse aucun fichier.
- Filtres : `H-Alpha, O-III, S-II, B` → `Ha, OIII, SII, B` ; `V` → `G`, `rp` → `R`, `w` → `L`. Un ensemble
  `gp, rp, ip` sans B ni V devient `B, G, R` (usage courant). Hubble : `F656N/F657N/F658N` → `Ha`, `F502N` → `OIII`,
  `F673N` → `SII`, `F435W/F438W/F439W` → `B`, `F555W` → `G`, `F625W/F675W` → `R` ; les autres gardent leur nom.
  Le nom d'origine reste dans l'en-tête (`ORIGFILT`), la mention dans `CREDIT`.

## Catalogue d'étoiles
Un fichier de 1 Go pour tous les projets, téléchargé à la demande (SourceForge). Le réglage `star_method` choisit comment les
étoiles sont reconnues avant d'être retirées : `shape` (leur forme), `catalogue`, ou `null` (le catalogue s'il est là).
- `GET /api/catalogue` → `{ready, bytes, received, method}` ; `method` = ce qui sert vraiment : sans le fichier, toujours `shape`.
- `POST /api/catalogue` : tâche `catalogue` (`project` vide). Annulée ou coupée, elle garde ce qui est reçu : la relancer continue.
  Finie, elle met `star_method` à `catalogue`. `catalogue_damaged` si la somme de contrôle est fausse (tout est à reprendre).
- `DELETE /api/catalogue` : l'efface, et renvoie le même état que `GET`.
- `built[].stars` : ce qui a servi : `shape`, `catalogue`, ou `unsolved` (ciel non reconnu : retirées d'après leur forme). `null`
  pour une pile plus ancienne.
- Changer de méthode rend `heavy.ready` faux : seul le retrait des étoiles est à refaire, et revenir retrouve l'ancien résultat.
- Une recette faite avec le catalogue a `algorithms.sky` : sans lui, `same_algorithms` est faux.

## Photos gardées dans un télescope
Le Seestar partage sa mémoire sur le réseau local (SMB, sans mot de passe). Rien n'y est écrit ni effacé.
- `POST /api/gallery {host?}` → `{host, sets: [{id, name, date, preview: bool, kinds: [{name, count, bytes, chosen}]}]}`,
  les plus récents d'abord. Un ensemble = un objet : ses dossiers `<nom>` et `<nom>_sub` réunis. `name` d'une sorte :
  `stacked | photos | pictures | videos` ; `chosen` = coché d'emblée. Sans `host`, le télescope est cherché sur le
  réseau (`gallery_not_found`) ; avec `host` (« adresse » ou « adresse:port »), `gallery_unreachable`.
- `GET /api/gallery/preview/{id}` → JPEG ; seulement l'`id` d'un ensemble trouvé (`gallery_expired` sinon).
- `POST /api/projects/{id}/gallery {set, kinds?: [noms]}` : tâche `gallery`. Copie dans
  `<projet>/telechargements/telescope-<objet>/` les fichiers qui n'y sont pas déjà, puis lit les photos comme
  `POST folders`. Résultat : `{files, failed, folder, frames}`. Annulée ou coupée (`gallery_lost`), elle garde les
  fichiers complets : la relancer copie la suite.

## Photos
- `GET /api/projects/{id}/frames` →
  `[{id, name, kind: light|dark|flat|bias|stacked, filter, exposure, date, object, width, height,
     measure: null | {stars, hfd, round, sky, noise}, problems: [damaged|nostars|blur|clouds|sky|trail],
     keep, manual}]` (`hfd` = taille des étoiles en px ; `manual` = choix fait par l'utilisateur).
- `POST /api/projects/{id}/frames {ids: [...], keep: true|false|null}` (null = revenir à l'avis automatique) → état complet.
- `GET /api/projects/{id}/frames/{frame}/image?width=400` → JPEG.

## Calcul lourd
- `POST /api/projects/{id}/build` : lance la tâche `build` ; ne calcule que ce qui manque.
  Résultat : `{built, lost: [noms], skipped: {filtre: n}, reused: [filtres], seconds}`.

- `heavy.filters[].calibration` = `{state: done|auto|none, dark, flat, bias, notes}` : `done` = photos déjà
  calibrées, `auto` = nombre de fichiers utilisés. `notes` : raisons d'un fichier laissé de côté
  (`dark_exposure|dark_gain|dark_temperature|dark_size|flat_filter|flat_size|flat_alone`).
- `GET /api/projects/{id}/calibration/{filtre}` → JPEG avant | après, seulement si `state` vaut `auto`.
- Défauts du capteur. `GET /api/projects/{id}/pixels` → `{photo, width, height, dead: [défaut], isolated: [défaut],
  total: {dead, isolated}, choice}` ; défaut = `{box: [x0, y0, x1, y1], count, kind: dead|hot|cold}` en pixels du
  capteur (les 60 plus marqués de chaque sorte). `not_found` pour une image en couleurs ou déjà empilée.
  `GET .../pixels/photo` → JPEG ; `GET .../pixels/zoom?x=&y=` → PNG tel quel | corrigé.
  Choix : `PATCH /api/projects/{id} {pixels: {dead: bool, isolated: bool, keep: [[x0, y0, x1, y1]]}}`
  (`keep` = zones laissées telles quelles) ; il rend `heavy.ready` faux et fait partie de la recette.
- Traces de satellites, d'après le dernier empilement. `GET /api/projects/{id}/trails` →
  `{photos: {id: {name, width, height, filter}}, trails: [{photo, line: [x0, y0, x1, y1], half}], choice}`.
  `GET .../trails/{photo}/photo` → JPEG ; `GET .../trails/{photo}/zoom?x0=&y0=&x1=&y1=` → PNG du couloir redressé,
  sur la photo en haut, dans la pile en bas. Choix : `PATCH /api/projects/{id} {trails: {mask: bool,
  keep: [[photo, x0, y0, x1, y1]]}}`, mêmes effets que `pixels`.
- Nuages partiels, d'après le dernier empilement. `GET /api/projects/{id}/clouds` → `{clouds: [{photo, name, filter,
  width, height, zones: ["0011…"], veil, part}], choice}` ; `zones` = grille de l'image, 1 = voilé ; `veil` = éclat
  restant des étoiles ; `part` = part de la photo. `GET .../clouds/{photo}/zoom` → PNG photo | pile ; la photo entière
  vient de `.../trails/{photo}/photo`. Choix : `PATCH /api/projects/{id} {clouds: {mask: bool, keep: [photo]}}`.
- `GET /api/projects/{id}/coverage/{filtre}` → PNG : nombre de poses utilisées par pixel (blanc = toutes).
  `built[].coverage` (0..1) : part moyenne des poses qui a servi. Un pixel touché par un satellite
  est écarté seul ; le reste de la pose est gardé. `built[].trails` : nombre de poses avec une trace détectée.

## Embellir
Une recette est un objet plat : tous les paramètres de `steps`, plus `palette`, `off: [étapes sautées]`
`optics` (0..100, netteté optique : étape LOURDE, un changement rend `heavy.ready` faux).
Étapes, dans l'ordre : `crop, gradient, palette, light, denoise, detail, colour, tone, stars`.
- `POST /api/projects/{id}/preview {recipe, view?: étape}` → JPEG ; `view` montre l'image à cette étape.
  En-tête `X-Size` : largeur et hauteur de l'image finale, en pixels.
  En-tête `X-Place` : matrice 2x3 (aperçu → image d'origine, en parts de chacune), puis largeur de l'image d'origine en
  largeurs d'aperçu. `view: "glow"` montre la lueur enlevée par `gradient`, avec la palette et la lumière de la photo, sur un
  ciel uni ; même chose à la loupe. Uniforme si rien n'est enlevé. Réglage `gradient: 4` = « sur mesure » : `zones: [[x, y, rayon]]` protège les objets, en parts de
  l'image d'origine (le rayon, en part de sa largeur). Réglage `gradient: 5` = « auto » : fond ajusté sur le ciel calme. En-tête
  `X-Auto`, dans ce cas seulement : `1` si la nébuleuse a pu être entamée, sinon `0`, puis le cercle à proposer (x, y, rayon).
  En-têtes : `X-Computed: tone,stars` (étapes recalculées, vide = tout en cache), `X-Ms: 94`.
- `POST /api/projects/{id}/loupe {recipe, x, y, width?, height?, view?}` → JPEG 1:1 ; `x`, `y` de 0 à 1.
- Palettes : `SHO` (Hubble), `GOLD` (Hubble doré), `FORAXX` (dynamique), `BLUEGOLD` (bleu et orange), `HSO`, `HOS` (Canada-France-Hawaï),
  `OHS`, `NATURAL` (couleurs proches du réel), `HOO` (bicolore), `HALRGB`, `LRGB`, `HARGB`, `RGB3` (R+V+B),
  `RGB` (caméra couleur), `DUO` (caméra couleur + filtre double bande), `CUSTOM`, `MONO`. `palettes` ne liste
  que celles que permettent les filtres présents. `CUSTOM` lit `mix` : `{pile: [rouge, vert, bleu]}`, parts -4..4 (une part négative retire),
  `base` : palette dont le mélange est parti (son rendu exact, plus les écarts avec `mixes[base]` du projet ; null = simple somme),
  et `vivid` : `{red|orange|yellow|green|cyan|blue|magenta: -100..100}`, saturation par couleur (0 = inchangée) ;
  piles possibles = `built[].filter` (pour `RGB` : `RGB.r`, `RGB.g`, `RGB.b`).
- `GET /api/projects/{id}/palettes?width=220` → `[{id, image}]` : l'image de l'utilisateur dans chaque
  palette, en `data:image/jpeg;base64`, pour choisir à l'œil.
- Cadrage : `mirror` (0 ou 1, gauche-droite, appliqué avant la rotation), `angle` (degrés, -180..180, positif = sens horaire ; le plus grand rectangle sans coin vide est
  choisi) puis `crop_left/right/top/bottom` (0..45, % du cadre **tourné**). Ces réglages s'appliquent à la
  fin : rien n'est recalculé. Pour dessiner un cadre avec poignées, demander l'aperçu avec les quatre
  `crop_*` à 0 et dessiner le cadre par-dessus.
- `view` accepte aussi les étapes lourdes : `stack` (pile brute), `optics`, `starless`, dans l'aperçu
  comme à la loupe (la netteté optique ne se voit bien qu'à la loupe).
- `POST /api/projects/{id}/steps {recipe, width?}` → `[{id, image}]` : une vignette de l'image après
  chaque étape (`stack, optics, starless, crop, ... stars`), en `data:image/jpeg;base64`.
- La recette est enregistrée avec `PATCH` (`recipe`) ; l'interface le fait quand l'utilisateur cesse de bouger.

## Exporter
- `POST /api/projects/{id}/export {formats: [share, screen, jpeg, png, tiff], screen}` : tâche `export`,
  `screen` (fond d'écran) = `{width, height, x, y, zoom}` : taille en pixels, centre du cadre en parts de l'image, zoom >= 1 ;
  résultat `[{kind, name, path, size}]` (`kind: recipe` pour le JSON, toujours produit).
  `software` dans la recette, et le champ standard « Software » de chaque image : « AstroCraft 0.1.0 (11451cb) », sans commit s'il est inconnu.
- `GET /api/projects/{id}/exports` → `[{kind, name, path, size, date}]` ;
  `GET /api/projects/{id}/exports/{name}` → le fichier.
- `GET /api/projects/{id}/recipe` → la recette JSON à télécharger.
- `POST /api/recipes/open` (corps = fichier .json, .jpg, .png ou .tif) → `{project, same_algorithms, fast}` :
  crée un projet à partir de la recette ; il reste à indiquer le dossier des photos brutes.
- Réglage `fast` (« Vitesse d'abord », éteint au départ) : la netteté se sert des transformées propres au processeur, et l'image change
  un peu d'un appareil à l'autre. Ses résultats ont leur place dans le cache ; la recette porte `algorithms.fast`. `fast` ci-dessus : il
  est allumé ici ou l'était pour la recette, et `same_algorithms` est alors faux.

## Télescope
- `GET /api/rig` →
  ```
  {connected, driver: null|"simulator"|"indi"|"alpaca", names: {mount, camera, wheel, focuser},
   mount: null | {ra, dec, altitude, azimuth, tracking, slewing, parked, altaz},     # degrés J2000
   camera: null | {width, height, temperature, exposing, exposure_left},
   filters: [noms] , filter: nom|null,     # sans la position qui bouche la caméra (« Dark »)
   focuser: null | {position, max, moving},
   session: null | {state: running|done|stopped|error, target, plan: [{filter, exposure, count, done}],
                    frames, remaining, last: {hfd, stars, name}, error: null|{code, params}},
   activity: null|slew|park|unpark|focus|shot|session, error: null|{code, params},  # dernier échec en arrière-plan
   shot: numéro du dernier cliché (change à chaque nouvelle image)}
  ```
- `GET /api/rig/discover` → `[{host, port, name, devices}]` : appareils Alpaca du réseau local.
- `POST /api/rig/connect {driver, host?, port?}` ; `POST /api/rig/disconnect`.
- `GET /api/targets?at=now` → `[{id, name: {fr, en}, kind, ra, dec, size, filters: "narrow"|"broad", difficulty: 1..3,
  altitude, best: "HH:MM"|null, best_altitude, visible}]`, meilleures d'abord ; `altitude` null si le lieu n'est pas réglé.
- `POST /api/rig/goto {target}` ou `{ra, dec}` (degrés J2000) ; `POST /api/rig/stop` : arrête TOUT mouvement et pose.
  L'ordre est ensuite vérifié auprès de la monture elle-même, et répété tant qu'elle bouge, suit ou ne répond pas
  (toutes les secondes, 30 s au plus). `error` vaut `stop_unconfirmed` après 5 s sans confirmation, puis s'efface si elle
  arrive. Un nouveau pointage met fin à la répétition. Même chose après un arrêt du chien de garde ou de fin de séance.
- `POST /api/rig/park`, `POST /api/rig/unpark`, `POST /api/rig/focus {steps}` (relatif).
- `POST /api/rig/shot {exposure, filter?}` : photo d'essai ; `GET /api/rig/shot.jpg?n=` → dernier cliché.
- `POST /api/rig/session {project, target, plan: [{filter, exposure, count}]}` : lance la séance ;
  les photos vont dans `<projet>/captures/`. `POST /api/rig/session/stop` : finit la pose en cours puis arrête.
