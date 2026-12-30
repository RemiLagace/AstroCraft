package io.github.remilagace.astrocraft;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.net.Uri;
import android.provider.MediaStore.Images.Media;
import android.util.Log;

import java.io.File;
import java.io.OutputStream;
import java.nio.file.Files;

/** Album « AstroCraft » de la Galerie : le dossier de l'application, lui, est invisible aux autres. */
class Album {
    /** Copie une image dans Pictures/AstroCraft. Android 10 ou plus, sans permission à demander. */
    static boolean add(Context context, String path, String type) {
        final ContentResolver files = context.getContentResolver();
        final File image = new File(path);
        final ContentValues about = new ContentValues();
        about.put(Media.DISPLAY_NAME, image.getName());
        about.put(Media.MIME_TYPE, type);
        about.put(Media.RELATIVE_PATH, "Pictures/AstroCraft");
        about.put(Media.IS_PENDING, 1); // cachée tant que la copie n'est pas finie
        Uri copy = null;
        try {
            copy = files.insert(Media.EXTERNAL_CONTENT_URI, about);
            try (OutputStream out = files.openOutputStream(copy)) {
                Files.copy(image.toPath(), out);
            }
            about.clear();
            about.put(Media.IS_PENDING, 0);
            return files.update(copy, about, null, null) == 1;
        } catch (Exception e) { // plus de place, stockage retiré...
            Log.w("AstroCraft", "album", e);
            if (copy != null)
                files.delete(copy, null, null);
            return false;
        }
    }
}
