// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync;

import android.app.Notification;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.os.Bundle;
import android.service.notification.NotificationListenerService;
import android.service.notification.StatusBarNotification;
import android.util.Base64;

import java.io.ByteArrayOutputStream;

import org.json.JSONException;
import org.json.JSONObject;

/**
 * Passes the notifications of the phone to the computer. Android asks the
 * user for this in its settings; without that nothing is read.
 */
public final class NotificationWatcher extends NotificationListenerService {
    private static volatile NotificationWatcher instance;

    @Override
    public void onListenerConnected() {
        instance = this;
        resend();
    }

    @Override
    public void onListenerDisconnected() {
        instance = null;
    }

    static boolean active() {
        return instance != null;
    }

    /** Tells the computer about everything that is shown right now. */
    static void resend() {
        NotificationWatcher w = instance;
        if (w == null) {
            return;
        }
        try {
            for (StatusBarNotification n : w.getActiveNotifications()) {
                w.onNotificationPosted(n);
            }
        } catch (RuntimeException ignored) {
            // The listener was taken away in the meantime.
        }
    }

    static void dismiss(String key) {
        NotificationWatcher w = instance;
        if (w != null && !key.isEmpty()) {
            try {
                w.cancelNotification(key);
            } catch (RuntimeException ignored) {
            }
        }
    }

    @Override
    public void onNotificationPosted(StatusBarNotification sbn) {
        SyncService service = SyncService.get();
        if (service == null || !service.connected()) {
            return;
        }
        Notification n = sbn.getNotification();
        // Running things (music, downloads, navigation) stay on the phone.
        // A call is running too, but that one the computer should show.
        boolean call = Notification.CATEGORY_CALL.equals(n.category);
        boolean running = sbn.isOngoing() || (n.flags & Notification.FLAG_FOREGROUND_SERVICE) != 0;
        if (sbn.getPackageName().equals(getPackageName())
                || (n.flags & Notification.FLAG_GROUP_SUMMARY) != 0
                || (running && !call)
                || n.visibility == Notification.VISIBILITY_SECRET) {
            return;
        }
        Bundle x = n.extras;
        CharSequence title = x.getCharSequence(Notification.EXTRA_TITLE);
        CharSequence text = x.getCharSequence(Notification.EXTRA_BIG_TEXT);
        if (text == null) {
            text = x.getCharSequence(Notification.EXTRA_TEXT);
        }
        if ((title == null || title.length() == 0) && (text == null || text.length() == 0)) {
            return;
        }
        try {
            JSONObject m = Session.message("notification")
                    .put("key", sbn.getKey())
                    .put("package", sbn.getPackageName())
                    .put("app", appName(sbn.getPackageName()))
                    .put("title", title == null ? "" : Session.clip(title.toString(), 300))
                    .put("text", text == null ? "" : Session.clip(text.toString(), 4000))
                    .put("time", sbn.getPostTime())
                    .put("clearable", sbn.isClearable());
            String icon = icon(sbn.getPackageName());
            if (icon != null) {
                m.put("icon", icon);
            }
            service.broadcast(m);
        } catch (JSONException ignored) {
        }
    }

    @Override
    public void onNotificationRemoved(StatusBarNotification sbn) {
        SyncService service = SyncService.get();
        if (service == null || !service.connected()) {
            return;
        }
        try {
            service.broadcast(Session.message("notification_gone").put("key", sbn.getKey()));
        } catch (JSONException ignored) {
        }
    }

    private String appName(String pkg) {
        PackageManager pm = getPackageManager();
        try {
            ApplicationInfo info = pm.getApplicationInfo(pkg, 0);
            return Session.clip(pm.getApplicationLabel(info).toString(), 100);
        } catch (PackageManager.NameNotFoundException e) {
            return pkg;
        }
    }

    /** The icon of the app as a small PNG in Base64, or null. */
    private String icon(String pkg) {
        try {
            Drawable d = getPackageManager().getApplicationIcon(pkg);
            Bitmap b = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888);
            d.setBounds(0, 0, 64, 64);
            d.draw(new Canvas(b));
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            b.compress(Bitmap.CompressFormat.PNG, 100, out);
            b.recycle();
            return out.size() > 24 * 1024 ? null : Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP);
        } catch (PackageManager.NameNotFoundException | RuntimeException e) {
            return null;
        }
    }
}
