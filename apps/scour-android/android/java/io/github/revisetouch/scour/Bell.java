package io.github.revisetouch.scour;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Handler;
import android.os.Looper;
import android.provider.Telephony;
import android.service.notification.NotificationListenerService;
import android.service.notification.StatusBarNotification;
import java.util.Map;
import java.util.TreeMap;

/**
 * How many notifications each application has waiting: the number on its
 * icon (docs/ANDROID.md §2). Android tells it to a listener the person allows
 * in the system's settings, and to nothing else.
 *
 * <p>Bound only while Scour's window is in sight: a listener the system keeps
 * bound keeps its process alive, and with it the library's memory, for as
 * long as the phone is on. The window asks for it when it shows
 * ({@link #wake}) and lets it go when it hides ({@link #sleep}); a listener
 * the system binds on its own, at a start or when it is allowed, lets itself
 * go if no window is there to show what it counts.
 *
 * <p>Only the application and how many: no notification's words are read.
 * What a launcher leaves out is left out here too — a group's summary, what
 * runs on (music, navigation, a download), and what the application's own
 * channel keeps off its icon.
 *
 * <p>The phone app's missed calls are counted apart, by the category the
 * system gives their notification ({@code missed_call}), whatever its
 * channel says of icons: how many, never who (§2). So are the messages the
 * messaging app the person chose says wait, by its package: its own
 * notices (a progress, a service, a promotion) left out.
 */
public final class Bell extends NotificationListenerService {
    private static volatile Bell live;
    /** {@code package\tcount} a line; empty while unbound. */
    private static volatile String counts = "";
    /** How many calls the phone app's notifications say were missed. */
    private static volatile int missed;
    /** How many messages the messaging app's notifications say wait. */
    private static volatile int texts;
    private static final long NUDGE_AFTER_MS = 1000;
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    /** The application, for {@link #NUDGE}. */
    private static volatile Context asked;

    @Override
    public void onListenerConnected() {
        live = this;
        if (!Scour.counting) {
            sleep();
            return;
        }
        count();
    }

    /** Let go of: what was counted is no longer known. A window that came
     *  back while it was being let go of asks for it again. */
    @Override
    public void onListenerDisconnected() {
        gone();
        if (Scour.counting) {
            wake(this);
        }
    }

    @Override
    public void onDestroy() {
        gone();
        super.onDestroy();
    }

    private void gone() {
        if (live == this) {
            live = null;
        }
        if (!counts.isEmpty() || missed != 0 || texts != 0) {
            counts = "";
            missed = 0;
            texts = 0;
            Scour.ring();
        }
    }

    @Override
    public void onNotificationPosted(StatusBarNotification sbn, RankingMap ranking) {
        count();
    }

    @Override
    public void onNotificationRemoved(StatusBarNotification sbn, RankingMap ranking) {
        count();
    }

    @Override
    public void onNotificationRankingUpdate(RankingMap ranking) {
        count();
    }

    private void count() {
        StatusBarNotification[] all;
        RankingMap ranking;
        try {
            all = getActiveNotifications();
            ranking = getCurrentRanking();
        } catch (RuntimeException e) {
            // Asked while being unbound.
            return;
        }
        Map<String, Integer> by = new TreeMap<>();
        Ranking r = new Ranking();
        // A phone app that groups its missed calls posts one per call and a
        // summary that counts them; one that does not, a single one whose
        // number counts them. Either way, the larger of the two.
        int calls = 0;
        int summed = 0;
        int wrote = 0;
        int wroteSummed = 0;
        String sms = null;
        try {
            sms = Telephony.Sms.getDefaultSmsPackage(this);
        } catch (RuntimeException e) {
            // No telephony.
        }
        for (StatusBarNotification sbn : all == null ? new StatusBarNotification[0] : all) {
            Notification n = sbn.getNotification();
            if (Notification.CATEGORY_MISSED_CALL.equals(n.category)) {
                if ((n.flags & Notification.FLAG_GROUP_SUMMARY) != 0) {
                    summed = Math.max(summed, n.number);
                } else {
                    calls += Math.max(1, n.number);
                }
            } else if (sbn.getPackageName().equals(sms) && message(n)) {
                if ((n.flags & Notification.FLAG_GROUP_SUMMARY) != 0) {
                    wroteSummed = Math.max(wroteSummed, n.number);
                } else {
                    wrote += Math.max(1, n.number);
                }
            }
            int left = Notification.FLAG_GROUP_SUMMARY
                    | Notification.FLAG_ONGOING_EVENT
                    | Notification.FLAG_FOREGROUND_SERVICE;
            if ((n.flags & left) != 0) {
                continue;
            }
            // The channel's own choice, not the ranking's: that one also
            // carries the system's switch for its own launcher's dots, off
            // on HyperOS, where it left out everything (7 December). Scour's
            // own setting stands for that switch.
            NotificationChannel channel = ranking != null && ranking.getRanking(sbn.getKey(), r)
                    ? r.getChannel() : null;
            if (channel != null && !channel.canShowBadge()) {
                continue;
            }
            Integer had = by.get(sbn.getPackageName());
            by.put(sbn.getPackageName(), (had == null ? 0 : had) + Math.max(1, n.number));
        }
        StringBuilder text = new StringBuilder();
        for (Map.Entry<String, Integer> e : by.entrySet()) {
            text.append(e.getKey()).append('\t').append(e.getValue()).append('\n');
        }
        String now = text.toString();
        int waiting = Math.max(calls, summed);
        int unread = Math.max(wrote, wroteSummed);
        if (!now.equals(counts) || waiting != missed || unread != texts) {
            counts = now;
            missed = waiting;
            texts = unread;
            Scour.ring();
        }
    }

    /** A notice of the messaging app's that is about a message: not one
     *  that runs on, nor its own progress, service or promotion. */
    private static boolean message(Notification n) {
        if ((n.flags & (Notification.FLAG_ONGOING_EVENT | Notification.FLAG_FOREGROUND_SERVICE)) != 0) {
            return false;
        }
        String c = n.category;
        return c == null
                || !(c.equals(Notification.CATEGORY_PROGRESS)
                        || c.equals(Notification.CATEGORY_SERVICE)
                        || c.equals(Notification.CATEGORY_STATUS)
                        || c.equals(Notification.CATEGORY_SYSTEM)
                        || c.equals(Notification.CATEGORY_ERROR)
                        || c.equals(Notification.CATEGORY_RECOMMENDATION)
                        || c.equals(Notification.CATEGORY_PROMO));
    }

    /** What is counted, for the library. */
    static String counts() {
        return counts;
    }

    /** The missed calls waiting, for the library. */
    static int missed() {
        return missed;
    }

    /** The messages waiting, for the library. */
    static int texts() {
        return texts;
    }

    /** Whether the person has allowed the listener in the system's settings. */
    static boolean allowed(Context context) {
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        return manager != null
                && manager.isNotificationListenerAccessGranted(new ComponentName(context, Bell.class));
    }

    /** The window shows: the listener bound again, when it is allowed.
     *
     *  <p>{@code requestRebind} only undoes {@link #sleep}. A listener the
     *  system tried to bind on its own and was refused is neither bound nor
     *  let go of, and for it the call does nothing: HyperOS refuses an
     *  application it may not start, at the phone's start and after a force
     *  stop (7 December), and the numbers never came back. So if none is
     *  bound a second later, the component is switched off and on, and the
     *  system binds it again — the window is there now, and it is let. */
    static void wake(Context context) {
        Bell bell = live;
        if (bell != null) {
            bell.count();
            return;
        }
        if (!allowed(context)) {
            return;
        }
        try {
            requestRebind(new ComponentName(context, Bell.class));
        } catch (RuntimeException e) {
            // Not allowed after all.
            return;
        }
        asked = context.getApplicationContext();
        MAIN.removeCallbacks(NUDGE);
        MAIN.postDelayed(NUDGE, NUDGE_AFTER_MS);
    }

    /** No listener came after {@link #wake}: see there. */
    private static final Runnable NUDGE = new Runnable() {
        @Override
        public void run() {
            Context context = asked;
            if (live != null || !Scour.counting || context == null || !allowed(context)) {
                return;
            }
            ComponentName me = new ComponentName(context, Bell.class);
            PackageManager packages = context.getPackageManager();
            try {
                packages.setComponentEnabledSetting(me,
                        PackageManager.COMPONENT_ENABLED_STATE_DISABLED, PackageManager.DONT_KILL_APP);
                packages.setComponentEnabledSetting(me,
                        PackageManager.COMPONENT_ENABLED_STATE_DEFAULT, PackageManager.DONT_KILL_APP);
            } catch (RuntimeException e) {
                // Left as it is: no numbers.
            }
        }
    };

    /** The window hides, or the setting is off: the listener let go of. */
    static void sleep() {
        Bell bell = live;
        if (bell == null) {
            return;
        }
        try {
            bell.requestUnbind();
        } catch (RuntimeException e) {
            // Already going.
        }
    }
}
