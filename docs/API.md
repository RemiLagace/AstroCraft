# AstroCraft engine API

The interface (`app/`) and the engine (`rust/`) are in the same program and talk through a small C API
(`rust/bridge/include/astrocraft.h`), without a network. The requests look like those of a web server:
`ac_start(home, locales)` once, then `ac_request("GET", "/api/projects", body, size)`, as many at the same time
as you like, outside the interface thread; `ac_free` gives back each reply, `ac_stop` cancels the job and disconnects
the telescope.

Requests and replies are JSON, except images and files. The engine **never sends sentences**:
it sends codes and parameters, translated by the interface (`app/locales/<language>.json`).

Error: 4xx status, body `{"error": {"code": "disk_full", "params": {"need": 12, "free": 3}}}`.
Translation key: `err.<code>`, with `{need}` and `{free}` replaced. A rejected field gives 400 and `invalid`.

## General
- `GET /api/info` → `{version, commit, locales: [{code, name}], home, quit}`; `commit` = git commit of the app (`-dirty`: modified folder), `null` if unknown; `quit` and `auto_quit` are always `false`; `name` = `language.name` key of the file.
- `GET /api/settings`, `PUT /api/settings`: `{language, night, latitude, longitude, indi_host, indi_port, auto_quit, star_method, fast, experimental, backup_photos}`
  (`null` = not set). Partial PUT accepted, returns the complete object. `language` stays `null`, and follows the system, until the user
  chooses one. `experimental` (off at first) only tells the interface to show what leads to the telescope.
  `backup_photos` (off at first, iOS only): the device backup also takes the photos dropped in the app's folder.
- `GET /api/browse?path=` → `{path, parent, folders: [{name, path}], fits, shortcuts: [{code, path, name?}], mount_first}`
  (`fits` = number of FITS files directly in the folder; shortcut codes: `home, pictures, downloads, captures`,
  and `drive` for each USB stick or other disk, with its name in `name`; `mount_first`: here, a USB stick must first be opened in the
  file manager to appear).
- `GET /api/job` → current job or `null`:
  `{id, kind, project, state: running|done|error|cancelled, progress: 0..1, step: {code, params}, error, result}`.
  `kind`: `scan | build | export | archives | gallery | follow | catalogue`. `POST /api/job/cancel`.
  `step` codes: `starting, scan.read{done,total}, scan.measure{done,total}, archive.download{done,total,size}, archive.prepare{filter}, stack.calibrate{filter},
  stack.stars{done,total}, stack.stack{filter,count}, stars.locate, stars.optics{filter}, stars.remove{filter}, catalogue.download{size,total,left} (MB; `left` = seconds left or `null`), catalogue.check, develop.prepare,
  export.render, export.write{format}`.
  Only one job at a time (`busy` otherwise).

## Projects
- `GET /api/projects` → `[{id, name, created, stacked}]`; `POST /api/projects {name}` → project.
- `GET /api/projects/{id}/contents` → `{path, bytes, photos, exports, users}`: what would go away with the project. `photos`: the ones AstroCraft
  took, copied or downloaded, kept in the project folder; `users`: names of the other projects that use them.
- `POST /api/projects/{id}/close` → `{path}`: closes its files, so that the interface can move this folder to the trash. `busy` during
  one of its jobs, `rig_busy` during a photo session. `DELETE /api/projects/{id}` → the remaining projects: erases it for good, for
  systems without a trash (phones). Neither ever touches the folders chosen by the user.
- `GET /api/projects/{id}` → complete state:
  ```
  {id, name, path, folders, credits: [credits to cite], picky, rejection, recipe, built: [{filter, count, exposure, margin, coverage, trails, stars}],
   ignored: {unreadable, work, other_format},
   wanted: null | {total, found, missing: [names]},         # imported recipe
   counts: {light, dark, flat, bias, stacked, kept},
   filters: [{filter, count, kept, exposure}],              # exposure = seconds kept
   heavy: {ready, filters: [{filter, count, calibration, stack, optics, starless}], error, skipped, reference},
   palettes: ["SHO", ...], steps: [{id, can_skip, params: {name: [min, max, default]}}], styles: {name: {...}}}
  ```
  `heavy.filters[].stack/optics/starless` = booleans, “already calculated, will be reused”.
  `heavy.ready` false ⇒ the heavy steps must be calculated again (“Update” button).
- `PATCH /api/projects/{id}` `{name?, picky?: tolerant|normal|strict, rejection?: soft|normal|strong, recipe?}` → complete state.
- `POST /api/projects/{id}/folders {path}`: adds a folder and starts the `scan` job. `{path: null}` reads the folders again.
  `DELETE /api/projects/{id}/folders {path}`: removes a folder from the list (does not touch the files).

## Public archives
Nothing is requested from the Internet without an action by the user; only the object and the criteria are sent.
- `GET /api/archives/sources` → `{sources: [{id: lco|jwst|hst|sky, kind, license, url}],
  suggestions: [{id, name: {fr, en}}], per_filter, max_per_filter}`.
- `GET /api/archives/search?q=M51&source=lco` → `{target: {name, ra, dec, size}, sets: [...]}` (from 1 to 60 s;
  one request per source, in parallel). `q`: name, `202.47 47.2` (degrees) or `13:29:52 +47:11:43`.
  A set = files that go together:
  ```
  {id, source, kind: exposures|finished, title, place?, telescope, instrument, date, date_end, field,
   filters: [{name, original, wavelength, count, exposure, bytes, chosen}],  # bytes = PER file
   files, bytes, preview: bool, credit, license}                             # bytes null = unknown
  ```
  `exposures` = calibrated photos to stack; `finished` = image already stacked. `chosen` = ticked from the start.
- `GET /api/archives/preview/{id}` → JPEG; only the `id` of a set that was found (`archive_expired` otherwise).
- `POST /api/projects/{id}/archives {set, filters?: [names], per_filter?: 12}`: `archives` job. Downloads into
  `<project>/telechargements/<set>/`, adds this folder and the `credits` entry, then reads the photos
  like `POST folders`. Result: `{files, failed, folder, frames}`. If cancelled, it leaves no files.
- Filters: `H-Alpha, O-III, S-II, B` → `Ha, OIII, SII, B`; `V` → `G`, `rp` → `R`, `w` → `L`. A set
  `gp, rp, ip` without B or V becomes `B, G, R` (common practice). Hubble: `F656N/F657N/F658N` → `Ha`, `F502N` → `OIII`,
  `F673N` → `SII`, `F435W/F438W/F439W` → `B`, `F555W` → `G`, `F625W/F675W` → `R`; the others keep their name.
  The original name stays in the header (`ORIGFILT`), the credit in `CREDIT`.

## Star catalogue
A 1 GB file for all projects, downloaded on request (SourceForge). The `star_method` setting chooses how
stars are recognised before they are removed: `shape` (their shape), `catalogue`, or `null` (the catalogue if it is there).
- `GET /api/catalogue` → `{ready, bytes, received, method}`; `method` = what is really used: without the file, always `shape`.
- `POST /api/catalogue`: `catalogue` job (`project` empty). If cancelled or cut off, it keeps what was received: starting it again continues.
  When finished, it sets `star_method` to `catalogue`. `catalogue_damaged` if the checksum is wrong (everything must be downloaded again).
- `DELETE /api/catalogue`: deletes it, and returns the same state as `GET`.
- `built[].stars`: what was used: `shape`, `catalogue`, or `unsolved` (sky not recognised: removed from their shape). `null`
  for an older stack.
- Changing the method makes `heavy.ready` false: only star removal has to be done again, and going back finds the old result.
- A recipe made with the catalogue has `algorithms.sky`: without the catalogue, `same_algorithms` is false.

## Photos kept in a telescope
The Seestar shares its storage on the local network (SMB, no password). Nothing is written or deleted there.
- `POST /api/gallery {host?}` → `{host, sets: [{id, name, date, preview: bool, kinds: [{name, count, bytes, chosen}]}]}`,
  most recent first. A set = an object: its folders `<name>` and `<name>_sub` together. `name` of a kind:
  `stacked | photos | pictures | videos`; `chosen` = ticked from the start. Without `host`, the telescope is searched for on the
  network (`gallery_not_found`); with `host` (“address” or “address:port”), `gallery_unreachable`.
- `GET /api/gallery/preview/{id}` → JPEG; only the `id` of a set that was found (`gallery_expired` otherwise).
- `POST /api/projects/{id}/gallery {set, kinds?: [names]}`: `gallery` job. Copies into
  `<project>/telechargements/telescope-<object>/` the files that are not already there, then reads the photos like
  `POST folders`. Result: `{files, failed, folder, frames}`. If cancelled or cut off (`gallery_lost`), it keeps the
  complete files: starting it again copies the rest. `busy` while this project follows a capture.

### Following a capture
The photos of an object are copied while the telescope takes them. The copy has its own thread, not a job: over the Wi-Fi of a telescope,
a photo takes almost as long to arrive as to be taken, so copying must go on during each stacking, and other jobs remain possible.
- `POST /api/projects/{id}/follow {set}`: starts, and returns the state. Only one at a time: it replaces the previous one. Only the `photos` kind, in the
  same folder as `POST gallery`. `busy` while this project copies from a telescope.
- `GET /api/follow` → `null` or `{project, set, name, state: copying|waiting|lost|error, received, total, error}`. `total`: photos in the telescope;
  `received`: those already copied. `lost`: the telescope does not answer, it is asked again every 10 s. `error`: stopped for good (disk full...).
  A photo that has just appeared is only copied once its size and date have stopped changing.
- `POST /api/follow/stop` → `null`. Nothing more is written in the project after the answer. Deleting or closing the project does the same.
- `POST /api/projects/{id}/follow/stack`: `follow` job. Reads the photos received, then does the same as `build` and gives the same result;
  `{built: null}` if nothing changed or if there is only one photo. Erases the stacks of the earlier rounds, except the last two.

## Photos
- `GET /api/projects/{id}/frames` →
  `[{id, name, kind: light|dark|flat|bias|stacked, filter, exposure, date, object, width, height,
     measure: null | {stars, hfd, round, sky, noise}, problems: [damaged|nostars|blur|clouds|sky|trail],
     keep, manual}]` (`hfd` = size of the stars in px; `manual` = choice made by the user).
- `POST /api/projects/{id}/frames {ids: [...], keep: true|false|null}` (null = go back to the automatic opinion) → complete state.
- `GET /api/projects/{id}/frames/{frame}/image?width=400` → JPEG.

## Heavy calculation
- `POST /api/projects/{id}/build`: starts the `build` job; only calculates what is missing. `photos_missing` (`{path}`: folder) if photos
  it has to read are no longer there.
  Result: `{built, lost: [names], skipped: {filter: n}, reused: [filters], seconds}`.

- `heavy.filters[].calibration` = `{state: done|auto|none, dark, flat, bias, notes}`: `done` = photos already
  calibrated, `auto` = number of files used. `notes`: reasons why a file was left out
  (`dark_exposure|dark_gain|dark_temperature|dark_size|flat_filter|flat_size|flat_alone`).
- `GET /api/projects/{id}/calibration/{filter}` → JPEG before | after, only if `state` is `auto`.
- Sensor defects. `GET /api/projects/{id}/pixels` → `{photo, width, height, dead: [defect], isolated: [defect],
  total: {dead, isolated}, choice}`; defect = `{box: [x0, y0, x1, y1], count, kind: dead|hot|cold}` in sensor
  pixels (the 60 most marked of each kind). `not_found` for a colour image or one already stacked.
  `GET .../pixels/photo` → JPEG; `GET .../pixels/zoom?x=&y=` → PNG as is | corrected.
  Choice: `PATCH /api/projects/{id} {pixels: {dead: bool, isolated: bool, keep: [[x0, y0, x1, y1]]}}`
  (`keep` = areas left as they are); it makes `heavy.ready` false and is part of the recipe.
- Satellite trails, from the last stacking. `GET /api/projects/{id}/trails` →
  `{photos: {id: {name, width, height, filter}}, trails: [{photo, line: [x0, y0, x1, y1], half}], choice}`.
  `GET .../trails/{photo}/photo` → JPEG; `GET .../trails/{photo}/zoom?x0=&y0=&x1=&y1=` → PNG of the straightened strip,
  on the photo at the top, in the stack at the bottom. Choice: `PATCH /api/projects/{id} {trails: {mask: bool,
  keep: [[photo, x0, y0, x1, y1]]}}`, same effects as `pixels`.
- Partial clouds, from the last stacking. `GET /api/projects/{id}/clouds` → `{clouds: [{photo, name, filter,
  width, height, zones: ["0011…"], veil, part}], choice}`; `zones` = grid of the image, 1 = veiled; `veil` = remaining
  brightness of the stars; `part` = share of the photo. `GET .../clouds/{photo}/zoom` → PNG photo | stack; the whole photo
  comes from `.../trails/{photo}/photo`. Choice: `PATCH /api/projects/{id} {clouds: {mask: bool, keep: [photo]}}`.
- `GET /api/projects/{id}/coverage/{filter}` → PNG: number of exposures used per pixel (white = all).
  `built[].coverage` (0..1): average share of the exposures that was used. A pixel touched by a satellite
  is rejected on its own; the rest of the exposure is kept. `built[].trails`: number of exposures with a detected trail.

## Enhance
`core` (0..100, step `light`) holds back the brightest part of the object. A recipe with a `brightness` but no `core` was made before
this setting: it is read as 0, and gives the same image as before. Without either, the starting value (50) applies.
A recipe is a flat object: all the parameters of `steps`, plus `palette`, `off: [skipped steps]`
`optics` (0..100, optical sharpening: HEAVY step, a change makes `heavy.ready` false).
Steps, in order: `crop, gradient, palette, light, denoise, detail, colour, tone, stars`.
- `POST /api/projects/{id}/preview {recipe, view?: step}` → JPEG; `view` shows the image at that step.
  `X-Size` header: width and height of the final image, in pixels.
  `X-Place` header: 2x3 matrix (preview → original image, in fractions of each), then the width of the original image in
  preview widths. `view: "glow"` shows the glow removed by `gradient`, with the palette and light of the photo, on a
  plain sky; the same goes for the magnifier. Uniform if nothing is removed. Setting `gradient: 4` = “custom”: `zones: [[x, y, radius]]` protects the objects, in fractions of
  the original image (the radius, as a fraction of its width). Setting `gradient: 5` = “auto”: background fitted to the calm sky. `X-Auto`
  header, in this case only: `1` if the object leaves too little calm sky (every stack then gets the gentle correction, `1`), otherwise `0`, then the circle to suggest (x, y, radius).
  Headers: `X-Computed: tone,stars` (steps calculated again, empty = everything from the cache), `X-Ms: 94`.
  `X-Histogram`: 64 pixel counts, from black to white, of the framed image without its stars; the last two bars are what
  `view: "burnt"` shows. Absent for `glow`, `mask` and the heavy steps.
- `POST /api/projects/{id}/loupe {recipe, x, y, width?, height?, view?}` → 1:1 JPEG; `x`, `y` from 0 to 1.
- Palettes: `SHO` (Hubble), `GOLD` (golden Hubble), `FORAXX` (dynamic), `BLUEGOLD` (blue and orange), `HSO`, `HOS` (Canada-France-Hawaii),
  `OHS`, `NATURAL` (colours close to reality), `HOO` (bicolour), `HALRGB`, `LRGB`, `HARGB`, `RGB3` (R+G+B),
  `RGB` (colour camera), `DUO` (colour camera + dual-band filter), `CUSTOM`, `MONO`. `palettes` only lists
  those that the available filters allow. `CUSTOM` reads `mix`: `{stack: [red, green, blue]}`, shares -4..4 (a negative share subtracts),
  `base`: palette the mix started from (its exact rendering, plus the differences from the project's `mixes[base]`; null = simple sum),
  and `vivid`: `{red|orange|yellow|green|cyan|blue|magenta: -100..100}`, saturation per colour (0 = unchanged);
  possible stacks = `built[].filter` (for `RGB`: `RGB.r`, `RGB.g`, `RGB.b`).
- `GET /api/projects/{id}/palettes?width=220` → `[{id, image}]`: the user's image in each
  palette, as `data:image/jpeg;base64`, to choose by eye.
- Framing: `mirror` (0 or 1, left-right, applied before the rotation), `angle` (degrees, -180..180, positive = clockwise; the largest rectangle without an empty corner is
  chosen) then `crop_left/right/top/bottom` (0..45, % of the **rotated** frame). These settings are applied at the
  end: nothing is calculated again. To draw a frame with handles, request the preview with the four
  `crop_*` at 0 and draw the frame on top.
- `view` also accepts the heavy steps: `stack` (raw stack), `optics`, `starless`, in the preview
  as well as in the magnifier (optical sharpening is only clearly visible there).
- `view: "mask"`: what was removed with the stars, in at least one filter of the palette. Black = untouched, grey = area filled in
  around a star, white = its light. Read by comparing the `optics` and `starless` stacks: nothing to stack again.
- `view: "burnt"`: the photo in dark grey, and in orange the parts of the object that turned all white, without any detail left. The
  stars have their own layer and do not count.
- `keep: [[x, y, radius]]`: circles, in the same frame as `zones`, where nothing is removed with the stars: the stars inside stay
  too. Only the rendering is calculated again, not the stacks. Black in the mask.
- `POST /api/projects/{id}/steps {recipe, width?}` → `[{id, image}]`: a thumbnail of the image after
  each step (`stack, optics, starless, crop, ... stars`), as `data:image/jpeg;base64`. `burnt` on one step at most: a clearly visible part of the object
  is all white, and this names the setting to change: `core` (step `light`) to raise, or `brightness`, `detail` or `contrast` to lower.
- The recipe is saved with `PATCH` (`recipe`); the interface does it when the user stops moving things.

## Export
- `POST /api/projects/{id}/export {formats: [share, screen, jpeg, png, tiff], screen}`: `export` job,
  `screen` (wallpaper) = `{width, height, x, y, zoom}`: size in pixels, centre of the frame in fractions of the image, zoom >= 1;
  result `[{kind, name, path, size}]` (`kind: recipe` for the JSON, always produced).
  `software` in the recipe, and the standard “Software” field of each image: “AstroCraft 0.1.0 (11451cb)”, without the commit if it is unknown.
- `GET /api/projects/{id}/exports` → `[{kind, name, path, size, date}]`;
  `GET /api/projects/{id}/exports/{name}` → the file. `DELETE` on the same address erases it for good and returns the list, for systems without
  a trash; elsewhere, the interface moves `path` to the trash.
- `GET /api/projects/{id}/recipe` → the JSON recipe to download.
- `POST /api/recipes/open` (body = .json, .jpg, .png or .tif file) → `{project, same_algorithms, fast}`:
  creates a project from the recipe; the folder of the raw photos still has to be given.
- `fast` setting (“Speed first”, off by default): sharpening uses the processor's own transforms, and the image changes
  a little from one device to another. Its results have their own place in the cache; the recipe carries `algorithms.fast`. `fast` above: it
  is on here or was on for the recipe, and `same_algorithms` is then false.

## Telescope
- `GET /api/rig` →
  ```
  {connected, driver: null|"simulator"|"indi"|"alpaca", names: {mount, camera, wheel, focuser},
   mount: null | {ra, dec, altitude, azimuth, tracking, slewing, parked, altaz},     # J2000 degrees
   camera: null | {width, height, temperature, exposing, exposure_left},
   filters: [names] , filter: name|null,     # without the position that blocks the camera (“Dark”)
   focuser: null | {position, max, moving},
   session: null | {state: running|done|stopped|error, target, plan: [{filter, exposure, count, done}],
                    frames, remaining, last: {hfd, stars, name}, error: null|{code, params}},
   activity: null|slew|park|unpark|focus|shot|session, error: null|{code, params},  # last background failure
   shot: number of the last picture (changes with each new image)}
  ```
- `GET /api/rig/discover` → `[{host, port, name, devices}]`: Alpaca devices on the local network.
- `POST /api/rig/connect {driver, host?, port?}`; `POST /api/rig/disconnect`.
- `GET /api/targets?at=now` → `[{id, name: {fr, en}, kind, ra, dec, size, filters: "narrow"|"broad", difficulty: 1..3,
  altitude, best: "HH:MM"|null, best_altitude, visible}]`, best first; `altitude` is null if the location is not set.
- `POST /api/rig/goto {target}` or `{ra, dec}` (J2000 degrees); `POST /api/rig/stop`: stops ALL movement and any exposure.
  The order is then checked with the mount itself, and repeated as long as it moves, tracks or does not answer
  (every second, 30 s at most). `error` becomes `stop_unconfirmed` after 5 s without confirmation, then clears if it
  arrives. A new slew ends the repetition. The same goes after a stop by the watchdog or at the end of a session.
- `POST /api/rig/park`, `POST /api/rig/unpark`, `POST /api/rig/focus {steps}` (relative).
- `POST /api/rig/shot {exposure, filter?}`: test photo; `GET /api/rig/shot.jpg?n=` → last picture.
- `POST /api/rig/session {project, target, plan: [{filter, exposure, count}]}`: starts the session;
  the photos go to `<project>/captures/`. `POST /api/rig/session/stop`: finishes the current exposure, then stops.
