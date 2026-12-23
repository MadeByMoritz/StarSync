// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync;

import android.Manifest;
import android.app.Activity;
import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

/** The one screen of the app: state, pairing, permissions, computers. */
public final class MainActivity extends Activity {
    private static final int PINK = 0xFFFF3D81;
    private static final int INK = 0xFFF2F2F5;
    private static final int DIM = 0xFFA8A8B6;
    private static final int GROUND = 0xFF16161C;
    private static final int CARD = 0xFF23232B;

    private LinearLayout root;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().setStatusBarColor(GROUND);
        getWindow().setNavigationBarColor(GROUND);
        ScrollView scroll = new ScrollView(this);
        scroll.setBackgroundColor(GROUND);
        scroll.setFitsSystemWindows(true);
        root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        int p = dp(20);
        root.setPadding(p, p, p, p);
        scroll.addView(root);
        setContentView(scroll);
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 1);
        }
        SyncService.start(this);
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        SyncService service = SyncService.get();
        if (request == 2 && service != null) {
            service.listenOnBluetooth();
        }
        show();
    }

    @Override
    protected void onResume() {
        super.onResume();
        SyncService.listener = () -> runOnUiThread(this::show);
        show();
    }

    @Override
    protected void onPause() {
        SyncService.listener = null;
        super.onPause();
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    private TextView text(String s, float size, int color, boolean bold) {
        TextView t = new TextView(this);
        t.setText(s);
        t.setTextSize(size);
        t.setTextColor(color);
        if (bold) {
            t.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        }
        t.setPadding(0, dp(4), 0, dp(4));
        return t;
    }

    private Button button(String label, boolean strong, View.OnClickListener l) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(strong ? 0xFFFFFFFF : INK);
        GradientDrawable g = new GradientDrawable();
        g.setCornerRadius(dp(8));
        g.setColor(strong ? PINK : CARD);
        if (!strong) {
            g.setStroke(dp(1), 0xFF3A3A46);
        }
        b.setBackground(g);
        b.setOnClickListener(l);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(8);
        b.setLayoutParams(lp);
        return b;
    }

    private LinearLayout card() {
        LinearLayout c = new LinearLayout(this);
        c.setOrientation(LinearLayout.VERTICAL);
        GradientDrawable g = new GradientDrawable();
        g.setCornerRadius(dp(12));
        g.setColor(CARD);
        c.setBackground(g);
        int p = dp(16);
        c.setPadding(p, p, p, p);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(14);
        c.setLayoutParams(lp);
        root.addView(c);
        return c;
    }

    private boolean listens() {
        String on = Settings.Secure.getString(getContentResolver(), "enabled_notification_listeners");
        return on != null && on.contains(new ComponentName(this, NotificationWatcher.class).flattenToString());
    }

    private void show() {
        root.removeAllViews();
        root.addView(text(getString(R.string.app_name), 28, INK, true));
        final SyncService service = SyncService.get();
        final Session s = service == null ? null : service.session();

        LinearLayout state = card();
        if (s == null) {
            state.addView(text(getString(R.string.status_waiting), 18, INK, true));
            state.addView(text(getString(R.string.hint_usb), 14, DIM, false));
        } else if (s.paired()) {
            state.addView(text(getString(R.string.status_connected, s.peerName), 18, INK, true));
            state.addView(text(getString(R.string.hint_connected), 14, DIM, false));
            state.addView(button(getString(R.string.send_clipboard), true, v ->
                    Toast.makeText(this, service.sendClipboard() ? R.string.sent : R.string.nothing_to_send, Toast.LENGTH_SHORT).show()));
        } else {
            state.addView(text(getString(R.string.status_unpaired, s.peerName), 18, INK, true));
            TextView code = text(SyncService.spaced(s.code), 40, PINK, true);
            code.setGravity(Gravity.CENTER);
            code.setLetterSpacing(0.1f);
            state.addView(code);
            state.addView(text(getString(s.wanted ? R.string.pair_waiting : R.string.pair_hint), 14, DIM, false));
            if (!s.wanted) {
                state.addView(button(getString(R.string.pair_yes), true, v -> s.pair()));
                if (s.offered) {
                    state.addView(button(getString(R.string.pair_no), false, v -> s.unpair()));
                }
            }
        }

        if (service != null && s != null && s.paired() && !service.mediaTitle.isEmpty()) {
            LinearLayout media = card();
            media.addView(text(getString(R.string.media_on_computer), 14, DIM, false));
            media.addView(text(service.mediaTitle, 18, INK, true));
            if (!service.mediaArtist.isEmpty()) {
                media.addView(text(service.mediaArtist, 14, DIM, false));
            }
            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            String[][] buttons = {
                {getString(R.string.media_previous), "previous"},
                {getString(service.mediaPlaying ? R.string.media_pause : R.string.media_play), "play_pause"},
                {getString(R.string.media_next), "next"},
            };
            for (final String[] b : buttons) {
                Button button = button(b[0], b[1].equals("play_pause"), v -> service.media(b[1]));
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
                lp.topMargin = dp(8);
                lp.setMarginEnd(dp(6));
                button.setLayoutParams(lp);
                row.addView(button);
            }
            media.addView(row);
        }

        LinearLayout rights = card();
        rights.addView(text(getString(R.string.rights_title), 16, INK, true));
        boolean listens = listens();
        rights.addView(text(getString(listens ? R.string.rights_notifications_on : R.string.rights_notifications_off), 14, DIM, false));
        rights.addView(button(getString(listens ? R.string.rights_notifications_change : R.string.rights_notifications_grant), !listens, v ->
                startActivity(new Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))));

        if (service != null) {
            boolean allowed = service.bluetoothAllowed();
            rights.addView(text(getString(!allowed ? R.string.rights_bluetooth_off
                    : service.bluetoothListening() ? R.string.rights_bluetooth_on : R.string.rights_bluetooth_radio), 14, DIM, false));
            if (!allowed) {
                rights.addView(button(getString(R.string.rights_bluetooth_grant), false, v ->
                        requestPermissions(new String[] {Manifest.permission.BLUETOOTH_CONNECT}, 2)));
            }
        }

        if (service != null && !service.identity().all().isEmpty()) {
            LinearLayout known = card();
            known.addView(text(getString(R.string.known_title), 16, INK, true));
            for (final String[] c : service.identity().all()) {
                // Two computers may carry the same name; the start of the
                // fingerprint tells them apart.
                known.addView(text(c[1] + " · " + c[0].substring(0, Math.min(8, c[0].length())), 15, INK, false));
                known.addView(button(getString(R.string.known_forget), false, v -> {
                    Session now = service.session();
                    if (now != null && now.peerFingerprint.equals(c[0])) {
                        now.unpair();
                    } else {
                        service.identity().unpair(c[0]);
                    }
                    show();
                }));
            }
        }
        root.addView(text(getString(R.string.about), 12, DIM, false));
    }
}
