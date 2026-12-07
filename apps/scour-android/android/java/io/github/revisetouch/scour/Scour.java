package io.github.revisetouch.scour;

import android.app.NativeActivity;
import android.os.Handler;
import android.os.Looper;
import android.view.SurfaceHolder;
import java.util.ArrayList;

/**
 * Scour's window, its surface drawn by the library rather than by views.
 *
 * <p>The system, told the window was drawn as soon as its surface existed,
 * took its start screen away while the surface was still empty. For the
 * quarter second until the first frame the launcher's icon, grown to the
 * window's size, showed through (7 December). Android asks a native
 * activity not to return from a redraw until it has drawn; the report for
 * a new surface is therefore held until the library says its first frame
 * is drawn ({@link #drawn}), or until {@link #PATIENCE_MS} has passed.
 */
public class Scour extends NativeActivity {
    /** The longest the start screen is kept for a library that never says. */
    private static final long PATIENCE_MS = 1500;

    private final Handler main = new Handler(Looper.getMainLooper());
    private final ArrayList<Runnable> held = new ArrayList<>();
    private final Runnable release = new Runnable() {
        @Override
        public void run() {
            release();
        }
    };
    /** A surface is new and nothing has been drawn on it yet. */
    private boolean holding;

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        holding = true;
        super.surfaceCreated(holder);
    }

    @Override
    public void surfaceRedrawNeededAsync(SurfaceHolder holder, Runnable drawingFinished) {
        if (!holding) {
            super.surfaceRedrawNeededAsync(holder, drawingFinished);
            return;
        }
        surfaceRedrawNeeded(holder);
        held.add(drawingFinished);
        if (held.size() == 1) {
            main.postDelayed(release, PATIENCE_MS);
        }
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        release();
        super.surfaceDestroyed(holder);
    }

    /** From the library's thread: the new surface has its first frame. */
    public void drawn() {
        main.post(release);
    }

    private void release() {
        main.removeCallbacks(release);
        holding = false;
        ArrayList<Runnable> done = new ArrayList<>(held);
        held.clear();
        for (Runnable r : done) {
            r.run();
        }
    }
}
