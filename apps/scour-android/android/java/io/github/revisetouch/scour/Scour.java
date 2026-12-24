package io.github.revisetouch.scour;

import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.view.SurfaceHolder;
import java.io.BufferedReader;
import java.io.File;
import java.io.FileReader;
import java.io.IOException;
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
 *
 * <p>The window turns sideways as the {@code turn=} setting says, read here
 * from the settings file before the window is made, so it never starts on
 * its side to be turned back: {@code screen}, the default, on a large screen
 * only (a tablet, a foldable opened), a phone kept upright; {@code never};
 * {@code always}. A film shown full screen turns it whatever the setting.
 *
 * <p>While it is in sight, and the {@code badges=} setting is on, the
 * notifications' listener is bound and counts ({@link Bell}); the library is
 * told each time the counts change ({@link #ring}).
 */
public class Scour extends NativeActivity {
    /** The longest the start screen is kept for a library that never says. */
    private static final long PATIENCE_MS = 1500;
    /** Android's own line between a phone and a large screen. */
    private static final int LARGE_DP = 600;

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
    /** The {@code turn=} setting. */
    private String turning = "screen";
    /** A film is on the whole screen. */
    private boolean film;
    /** Between {@code onStart} and {@code onStop}. */
    private boolean started;
    /** The launcher's window is in sight and wants the notifications counted. */
    static volatile boolean counting;
    /** The library has bound {@link #rung} and listens. */
    private static volatile boolean heard;

    /** The library's, bound when its window starts: the counts changed. */
    private static native void rung();

    @Override
    protected void onCreate(Bundle saved) {
        turning = setting("turn", "screen");
        super.onCreate(saved);
        turn();
    }

    @Override
    protected void onStart() {
        super.onStart();
        started = true;
        count();
    }

    @Override
    protected void onStop() {
        started = false;
        count();
        super.onStop();
    }

    /** The listener bound while the window shows, and the setting is on. The
     *  picker, in a process of its own, lists no applications. */
    private void count() {
        boolean on = started && getClass() == Scour.class && setting("badges", "on").equals("on");
        counting = on;
        if (on) {
            Bell.wake(this);
        } else {
            Bell.sleep();
        }
    }

    /** The counts changed: the library told, once it listens. */
    static void ring() {
        if (!heard) {
            return;
        }
        try {
            rung();
        } catch (UnsatisfiedLinkError e) {
            heard = false;
        }
    }

    /** From the library: {@link #rung} is bound. */
    public void hear() {
        heard = true;
    }

    /** From the library: each application's count, {@code package\tcount} a line. */
    public String bells() {
        return Bell.counts();
    }

    /** From the library: how many missed calls the phone app's
     *  notifications say are waiting; none while the listener is not bound. */
    public int missed() {
        return Bell.missed();
    }

    /** From the library: how many messages the messaging app's
     *  notifications say wait to be read; none while the listener is not
     *  bound. */
    public int texts() {
        return Bell.texts();
    }

    /** From the library: whether the listener is allowed. */
    public boolean bellsAllowed() {
        return Bell.allowed(this);
    }

    /** From the library: the setting turned on or off. */
    public void bellsWanted() {
        main.post(new Runnable() {
            @Override
            public void run() {
                count();
            }
        });
    }

    /** From the library: the system's page where the listener is allowed,
     *  Scour's own line of it where the system has one. */
    public void askBells() {
        main.post(new Runnable() {
            @Override
            public void run() {
                Intent own = new Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                        .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME,
                                new ComponentName(Scour.this, Bell.class).flattenToString());
                try {
                    startActivity(own);
                } catch (ActivityNotFoundException e) {
                    try {
                        startActivity(new Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS));
                    } catch (ActivityNotFoundException none) {
                        // No such page on this phone.
                    }
                }
            }
        });
    }

    /** A foldable opened or closed is a screen of another size. */
    @Override
    public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        turn();
    }

    /** From the library: the setting chosen. */
    public void turning(final String how) {
        main.post(new Runnable() {
            @Override
            public void run() {
                turning = how;
                turn();
            }
        });
    }

    /** From the library: a film on the whole screen, or no longer. */
    public void film(final boolean on) {
        main.post(new Runnable() {
            @Override
            public void run() {
                film = on;
                turn();
            }
        });
    }

    private void turn() {
        int to;
        if (film) {
            to = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE;
        } else if (sideways()) {
            to = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED;
        } else {
            to = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT;
        }
        if (getRequestedOrientation() != to) {
            setRequestedOrientation(to);
        }
    }

    private boolean sideways() {
        if (turning.equals("always")) {
            return true;
        }
        if (turning.equals("never")) {
            return false;
        }
        return getResources().getConfiguration().smallestScreenWidthDp >= LARGE_DP;
    }

    /** A {@code key=value} line of the library's settings file. */
    private String setting(String key, String otherwise) {
        File file = new File(getFilesDir(), "phone.conf");
        String prefix = key + "=";
        try (BufferedReader r = new BufferedReader(new FileReader(file))) {
            for (String line = r.readLine(); line != null; line = r.readLine()) {
                if (line.startsWith(prefix)) {
                    return line.substring(prefix.length()).trim();
                }
            }
        } catch (IOException e) {
            // No file yet: the default.
        }
        return otherwise;
    }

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
