package io.github.revisetouch.scour;

import android.app.NativeActivity;
import android.os.Bundle;
import android.os.Process;
import java.lang.ref.WeakReference;

/**
 * Scour as another app's file picker: the same window and library as the
 * launcher's activity, in a process of its own ({@code :pick}), opened in the
 * asking app's task. The Rust side reads the request from the intent and sets
 * the result (docs/ANDROID.md §12).
 *
 * <p>A process of its own because Slint keeps one event loop per process to
 * wake: a second window beside the launcher's would take its answers. The
 * process ends with the pick, so the next one starts clean and an index the
 * picker opened is let go for the app.
 */
public final class Pick extends NativeActivity {
    /** The pick on screen; an older one is cancelled when another begins. */
    private static WeakReference<Pick> live = new WeakReference<>(null);

    @Override
    protected void onCreate(Bundle saved) {
        Pick older = live.get();
        if (older != null && older != this && !older.isFinishing()) {
            older.finish();
        }
        live = new WeakReference<>(this);
        super.onCreate(saved);
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        // The library's thread has returned by now; the result went with
        // finish(). Nothing of the pick is left to keep but its process.
        if (live.get() == this && isFinishing()) {
            live = new WeakReference<>(null);
            Process.killProcess(Process.myPid());
        }
    }
}
