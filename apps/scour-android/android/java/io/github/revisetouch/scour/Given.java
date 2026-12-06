package io.github.revisetouch.scour;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.util.Locale;

/**
 * The files Scour hands to another app, read through an address of Scour's
 * own: {@code content://<package>.files/storage/emulated/0/…}, the file's
 * path after the authority. Not exported: only an app given an address by a
 * pick, through {@code FLAG_GRANT_READ_URI_PERMISSION}, may read it, and that
 * address alone. Read only, and only what is on the phone's shared storage or
 * a card — never the app's own folder, where the index is.
 */
public final class Given extends ContentProvider {
    private static final String[] COLUMNS = {
        OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE, "mime_type", "last_modified"
    };

    @Override
    public boolean onCreate() {
        return true;
    }

    /** The file an address names, if it is one this provider gives. */
    private static File file(Uri uri) throws FileNotFoundException {
        String path = uri.getPath();
        if (path == null) {
            throw new FileNotFoundException("no path");
        }
        File file;
        try {
            file = new File(path).getCanonicalFile();
        } catch (IOException e) {
            throw new FileNotFoundException(e.getMessage());
        }
        if (!file.getPath().startsWith("/storage/") || !file.isFile()) {
            throw new FileNotFoundException("not given: " + uri);
        }
        return file;
    }

    private static String type(File file) {
        String name = file.getName();
        int dot = name.lastIndexOf('.');
        if (dot >= 0) {
            String ext = name.substring(dot + 1).toLowerCase(Locale.ROOT);
            String mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
            if (mime != null) {
                return mime;
            }
        }
        return "application/octet-stream";
    }

    @Override
    public String getType(Uri uri) {
        try {
            return type(file(uri));
        } catch (FileNotFoundException e) {
            return null;
        }
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new SecurityException("read only");
        }
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] args,
            String order) {
        File file;
        try {
            file = file(uri);
        } catch (FileNotFoundException e) {
            return null;
        }
        String[] asked = projection != null ? projection : COLUMNS;
        String[] columns = new String[asked.length];
        Object[] row = new Object[asked.length];
        int n = 0;
        for (String c : asked) {
            Object value;
            if (OpenableColumns.DISPLAY_NAME.equals(c)) {
                value = file.getName();
            } else if (OpenableColumns.SIZE.equals(c)) {
                value = file.length();
            } else if ("mime_type".equals(c)) {
                value = type(file);
            } else if ("last_modified".equals(c)) {
                value = file.lastModified();
            } else {
                continue;
            }
            columns[n] = c;
            row[n] = value;
            n++;
        }
        String[] named = new String[n];
        Object[] values = new Object[n];
        System.arraycopy(columns, 0, named, 0, n);
        System.arraycopy(row, 0, values, 0, n);
        MatrixCursor cursor = new MatrixCursor(named, 1);
        cursor.addRow(values);
        return cursor;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException("read only");
    }

    @Override
    public int delete(Uri uri, String selection, String[] args) {
        throw new UnsupportedOperationException("read only");
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] args) {
        throw new UnsupportedOperationException("read only");
    }
}
