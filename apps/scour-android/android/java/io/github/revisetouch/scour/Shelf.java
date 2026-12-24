package io.github.revisetouch.scour;

import android.content.Context;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.graphics.Point;
import android.os.Bundle;
import android.os.CancellationSignal;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.provider.DocumentsContract.Root;
import android.provider.DocumentsProvider;
import android.webkit.MimeTypeMap;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;

/**
 * Scour as a place in the system's file chooser, beside the phone's storage
 * and Drive: what an app asking with {@code OPEN_DOCUMENT} sees, as no app is
 * offered there (docs/ANDROID.md §12). Its top is the newest files; the
 * chooser's search box is a Scour query, {@code ext:pdf size:>1mb} too.
 *
 * <p>The search is the library's ({@link #ask}), over the service's socket
 * as every face asks it. A document is a file's path; a folder found opens
 * as the disk lists it. Read only, and only what is on the phone's shared
 * storage or a card — as {@link Given}.
 *
 * <p>In a process of its own ({@code :shelf}): the library is told the
 * application here, which the launcher's process learns from its activity's
 * glue, once and never again.
 */
public final class Shelf extends DocumentsProvider {
    static {
        System.loadLibrary("scour_android");
    }

    /**
     * The paths of the files {@code query} finds, a line each, the newest
     * first; an empty query the newest files. {@code types} are the MIME
     * types asked for, a line each, none for any. Null when the service has
     * not answered.
     */
    private static native String ask(Context context, String query, String types);

    private static final String ROOT = "scour";
    /** The top: not a path, so never a file's id. */
    private static final String TOP = "scour";

    private static final String[] ROOT_COLUMNS = {
        Root.COLUMN_ROOT_ID, Root.COLUMN_FLAGS, Root.COLUMN_TITLE, Root.COLUMN_ICON,
        Root.COLUMN_DOCUMENT_ID, Root.COLUMN_QUERY_ARGS,
    };
    private static final String[] DOCUMENT_COLUMNS = {
        Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
        Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED, Document.COLUMN_FLAGS,
        Document.COLUMN_SUMMARY,
    };

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Cursor queryRoots(String[] projection) {
        Context context = getContext();
        MatrixCursor cursor = new MatrixCursor(or(projection, ROOT_COLUMNS));
        MatrixCursor.RowBuilder row = cursor.newRow();
        row.add(Root.COLUMN_ROOT_ID, ROOT);
        row.add(Root.COLUMN_FLAGS, Root.FLAG_SUPPORTS_SEARCH | Root.FLAG_LOCAL_ONLY);
        row.add(Root.COLUMN_TITLE,
                context.getApplicationInfo().loadLabel(context.getPackageManager()).toString());
        row.add(Root.COLUMN_ICON, context.getApplicationInfo().icon);
        row.add(Root.COLUMN_DOCUMENT_ID, TOP);
        row.add(Root.COLUMN_QUERY_ARGS, DocumentsContract.QUERY_ARG_DISPLAY_NAME + "\n"
                + DocumentsContract.QUERY_ARG_MIME_TYPES + "\n"
                + DocumentsContract.QUERY_ARG_FILE_SIZE_OVER + "\n"
                + DocumentsContract.QUERY_ARG_LAST_MODIFIED_AFTER);
        return cursor;
    }

    @Override
    public Cursor queryDocument(String id, String[] projection) throws FileNotFoundException {
        MatrixCursor cursor = new MatrixCursor(or(projection, DOCUMENT_COLUMNS));
        if (TOP.equals(id)) {
            MatrixCursor.RowBuilder row = cursor.newRow();
            row.add(Document.COLUMN_DOCUMENT_ID, TOP);
            row.add(Document.COLUMN_DISPLAY_NAME, getContext().getApplicationInfo()
                    .loadLabel(getContext().getPackageManager()).toString());
            row.add(Document.COLUMN_MIME_TYPE, Document.MIME_TYPE_DIR);
            row.add(Document.COLUMN_FLAGS, Document.FLAG_DIR_PREFERS_LAST_MODIFIED);
        } else {
            add(cursor, file(id));
        }
        return cursor;
    }

    @Override
    public Cursor queryChildDocuments(String parent, String[] projection, String order)
            throws FileNotFoundException {
        return children(parent, projection, null);
    }

    @Override
    public Cursor queryChildDocuments(String parent, String[] projection, Bundle args)
            throws FileNotFoundException {
        return children(parent, projection,
                args == null ? null : args.getStringArray(DocumentsContract.QUERY_ARG_MIME_TYPES));
    }

    /** The top's newest files, of the types asked if the chooser says; a folder's own. */
    private Cursor children(String parent, String[] projection, String[] types)
            throws FileNotFoundException {
        MatrixCursor cursor = new MatrixCursor(or(projection, DOCUMENT_COLUMNS));
        if (TOP.equals(parent)) {
            found(cursor, "", types);
            return cursor;
        }
        File dir = file(parent);
        File[] files = dir.listFiles();
        if (files != null) {
            for (File f : files) {
                if (!f.getName().startsWith(".")) {
                    add(cursor, f);
                }
            }
        }
        return cursor;
    }

    @Override
    public Cursor querySearchDocuments(String root, String query, String[] projection) {
        MatrixCursor cursor = new MatrixCursor(or(projection, DOCUMENT_COLUMNS));
        found(cursor, query == null ? "" : query, null);
        return cursor;
    }

    /**
     * The chooser's search as a Scour query: what was typed as it is, and the
     * chips the chooser offers — a type, a size, a date — as the terms that
     * say the same.
     */
    @Override
    public Cursor querySearchDocuments(String root, String[] projection, Bundle args) {
        StringBuilder query = new StringBuilder();
        String typed = args.getString(DocumentsContract.QUERY_ARG_DISPLAY_NAME);
        if (typed != null) {
            query.append(typed.trim());
        }
        long over = args.getLong(DocumentsContract.QUERY_ARG_FILE_SIZE_OVER, -1);
        if (over >= 0) {
            query.append(" size:>").append(over);
        }
        long after = args.getLong(DocumentsContract.QUERY_ARG_LAST_MODIFIED_AFTER, -1);
        if (after >= 0) {
            query.append(" dm:>")
                    .append(new SimpleDateFormat("yyyy-MM-dd", Locale.ROOT).format(new Date(after)));
        }
        MatrixCursor cursor = new MatrixCursor(or(projection, DOCUMENT_COLUMNS));
        found(cursor, query.toString().trim(),
                args.getStringArray(DocumentsContract.QUERY_ARG_MIME_TYPES));
        return cursor;
    }

    /** The files Scour finds for {@code query}, each a row. */
    private void found(MatrixCursor cursor, String query, String[] types) {
        String asked = types == null ? "" : String.join("\n", types);
        String paths = ask(getContext(), query, asked);
        if (paths == null) {
            return;
        }
        for (String path : paths.split("\n")) {
            if (path.isEmpty()) {
                continue;
            }
            try {
                add(cursor, file(path));
            } catch (FileNotFoundException gone) {
                // Removed since the index saw it: not offered.
            }
        }
    }

    @Override
    public ParcelFileDescriptor openDocument(String id, String mode, CancellationSignal signal)
            throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new SecurityException("read only");
        }
        return ParcelFileDescriptor.open(file(id), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    /** A picture is its own thumbnail: the chooser draws it at the size it needs. */
    @Override
    public AssetFileDescriptor openDocumentThumbnail(String id, Point size,
            CancellationSignal signal) throws FileNotFoundException {
        File file = file(id);
        if (!type(file).startsWith("image/")) {
            throw new FileNotFoundException("no thumbnail");
        }
        return new AssetFileDescriptor(
                ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY), 0,
                AssetFileDescriptor.UNKNOWN_LENGTH);
    }

    @Override
    public String getDocumentType(String id) throws FileNotFoundException {
        if (TOP.equals(id)) {
            return Document.MIME_TYPE_DIR;
        }
        File file = file(id);
        return file.isDirectory() ? Document.MIME_TYPE_DIR : type(file);
    }

    /** One row: the file, named by its path; the folder it is in beneath its name. */
    private static void add(MatrixCursor cursor, File file) {
        boolean dir = file.isDirectory();
        String mime = dir ? Document.MIME_TYPE_DIR : type(file);
        int flags = mime.startsWith("image/") ? Document.FLAG_SUPPORTS_THUMBNAIL : 0;
        String where = file.getParent();
        if (where != null && where.startsWith("/storage/emulated/0")) {
            where = where.substring("/storage/emulated/0".length());
        }
        MatrixCursor.RowBuilder row = cursor.newRow();
        row.add(Document.COLUMN_DOCUMENT_ID, file.getPath());
        row.add(Document.COLUMN_DISPLAY_NAME, file.getName());
        row.add(Document.COLUMN_MIME_TYPE, mime);
        row.add(Document.COLUMN_SIZE, dir ? null : file.length());
        row.add(Document.COLUMN_LAST_MODIFIED, file.lastModified());
        row.add(Document.COLUMN_FLAGS, flags);
        row.add(Document.COLUMN_SUMMARY, where == null || where.isEmpty() ? "/" : where);
    }

    /** The file an id names, if it is one this provider shows. */
    private static File file(String id) throws FileNotFoundException {
        File file;
        try {
            file = new File(id).getCanonicalFile();
        } catch (IOException e) {
            throw new FileNotFoundException(e.getMessage());
        }
        if (!file.getPath().startsWith("/storage/") || !file.exists()) {
            throw new FileNotFoundException("not shown: " + id);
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

    private static String[] or(String[] asked, String[] all) {
        return asked != null ? asked : all;
    }
}
