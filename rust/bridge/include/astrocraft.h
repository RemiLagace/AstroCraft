/* Moteur d'AstroCraft vu de l'interface Qt : les mêmes routes que docs/API.md, sans réseau. */
#ifndef ASTROCRAFT_H
#define ASTROCRAFT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct AcReply {
    int32_t status;       /* comme en HTTP : 200, 400, 404, 409... */
    const char *type;     /* "application/json", "image/jpeg"... */
    const uint8_t *data;
    size_t size;
    const char *headers;  /* objet JSON : {"X-Size": "1920,1080", ...} */
    void *own;            /* réservé au moteur */
} AcReply;

/* À appeler une fois, avant tout. `home` : dossier des projets ; `locales` : dossier des langues. */
void ac_start(const char *home, const char *locales);

/* `path` commence par "/api/", paramètres compris. Peut durer : à appeler hors du fil de
 * l'interface. Plusieurs appels à la fois sont permis. */
AcReply *ac_request(const char *method, const char *path, const uint8_t *body, size_t size);

void ac_free(AcReply *reply);

/* Annule la tâche et débranche le télescope. Le processus peut ensuite se terminer. */
void ac_stop(void);

#ifdef __cplusplus
}
#endif
#endif
