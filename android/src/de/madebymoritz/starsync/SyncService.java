// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothManager;
import android.bluetooth.BluetoothServerSocket;
import android.bluetooth.BluetoothSocket;
import android.content.BroadcastReceiver;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.AudioManager;
import android.media.MediaPlayer;
import android.media.RingtoneManager;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.Uri;
import android.os.BatteryManager;
import android.os.Build;
import android.os.IBinder;

import java.io.IOException;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;

import org.json.JSONException;
import org.json.JSONObject;

/**
 * Waits for the computer and keeps the connection while the app is not on
 * the screen. Over USB the computer comes through the debugging bridge to
 * the local socket "starsync".
 */
public final class SyncService extends Service {
    static final String SOCKET = "starsync";
    /** The Bluetooth service computers look for; docs/PROTOKOLL.md. */
    static final java.util.UUID BLUETOOTH = java.util.UUID.fromString("7df55810-8565-4013-8469-5e55af4760ba");
    static final String ACTION_PAIR = "de.madebymoritz.starsync.PAIR";
    static final String ACTION_REJECT = "de.madebymoritz.starsync.REJECT";
    static final String ACTION_STOP_RING = "de.madebymoritz.starsync.STOP_RING";
    /** Followed by what to do: play_pause, next or previous. */
    static final String ACTION_MEDIA = "de.madebymoritz.starsync.MEDIA.";
    private static final String STATUS = "status";
    private static final String EVENTS = "events";
    private static final String MEDIA = "media";
    private static final int ID_STATUS = 1;
    private static final int ID_PAIR = 2;
    private static final int ID_RING = 3;
    private static final int ID_LINK = 4;
    private static final int ID_FILE = 5;
    private static final int ID_MEDIA = 6;

    private static volatile SyncService instance;
    /** Called on any thread when something the screen shows has changed. */
    static volatile Runnable listener;

    private Identity identity;
    private LocalServerSocket server;
    private final List<Session> sessions = new CopyOnWriteArrayList<>();
    private MediaPlayer ringer;
    private int volumeBefore = -1;
    private String lastFromComputer;
    private int battery = -1;
    private boolean charging;

    static SyncService get() {
        return instance;
    }

    static void start(Context c) {
        c.startForegroundService(new Intent(c, SyncService.class));
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public void onCreate() {
        super.onCreate();
        instance = this;
        identity = new Identity(this);
        NotificationManager nm = getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel(STATUS, getString(R.string.channel_status), NotificationManager.IMPORTANCE_MIN));
        nm.createNotificationChannel(new NotificationChannel(EVENTS, getString(R.string.channel_events), NotificationManager.IMPORTANCE_HIGH));
        nm.createNotificationChannel(new NotificationChannel(MEDIA, getString(R.string.channel_media), NotificationManager.IMPORTANCE_LOW));
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(ID_STATUS, status(), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        } else {
            startForeground(ID_STATUS, status());
        }
        registerReceiver(power, new IntentFilter(Intent.ACTION_BATTERY_CHANGED));
        registerReceiver(radio, new IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED));
        Thread t = new Thread(this::listen, "starsync-usb");
        t.setDaemon(true);
        t.start();
        listenOnBluetooth();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent == null ? null : intent.getAction();
        Session s = session();
        if (ACTION_PAIR.equals(action) && s != null) {
            s.pair();
            getSystemService(NotificationManager.class).cancel(ID_PAIR);
        } else if (ACTION_REJECT.equals(action) && s != null) {
            s.unpair();
            getSystemService(NotificationManager.class).cancel(ID_PAIR);
        } else if (ACTION_STOP_RING.equals(action)) {
            ring(false);
        } else if (action != null && action.startsWith(ACTION_MEDIA)) {
            media(action.substring(ACTION_MEDIA.length()));
        }
        return START_STICKY;
    }

    @Override
    public void onDestroy() {
        instance = null;
        unregisterReceiver(power);
        unregisterReceiver(radio);
        closeBluetooth();
        ring(false);
        try {
            if (server != null) {
                server.close();
            }
        } catch (IOException ignored) {
        }
        for (Session s : sessions) {
            s.close();
        }
        super.onDestroy();
    }

    // --- connections ---

    private void listen() {
        try {
            server = new LocalServerSocket(SOCKET);
            while (true) {
                LocalSocket socket = server.accept();
                // Only the debugging bridge may come in: it runs as the
                // shell (2000) or as root. Other apps are turned away.
                int uid = socket.getPeerCredentials().getUid();
                if (uid != 2000 && uid != 0) {
                    socket.close();
                    continue;
                }
                try {
                    TlsStream tls = new TlsStream(identity.engine(), socket.getInputStream(), socket.getOutputStream());
                    Thread t = new Thread(new Session(this, identity, tls, "usb"), "starsync-session");
                    t.setDaemon(true);
                    t.start();
                } catch (java.security.GeneralSecurityException e) {
                    socket.close();
                }
            }
        } catch (IOException e) {
            android.util.Log.w("StarSync", "no longer listening: " + e);
        }
    }

    // --- Bluetooth ---

    private BluetoothServerSocket bluetoothServer;

    private final BroadcastReceiver radio = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            int state = i.getIntExtra(BluetoothAdapter.EXTRA_STATE, BluetoothAdapter.ERROR);
            if (state == BluetoothAdapter.STATE_ON) {
                listenOnBluetooth();
            } else if (state == BluetoothAdapter.STATE_TURNING_OFF || state == BluetoothAdapter.STATE_OFF) {
                closeBluetooth();
            }
        }
    };

    /** Whether Android lets this app use Bluetooth connections. */
    boolean bluetoothAllowed() {
        return Build.VERSION.SDK_INT < 31 || checkSelfPermission(android.Manifest.permission.BLUETOOTH_CONNECT) == android.content.pm.PackageManager.PERMISSION_GRANTED;
    }

    boolean bluetoothListening() {
        return bluetoothServer != null;
    }

    private synchronized void closeBluetooth() {
        if (bluetoothServer != null) {
            try {
                bluetoothServer.close();
            } catch (IOException ignored) {
            }
            bluetoothServer = null;
        }
    }

    /**
     * Offers the service of StarSync to paired computers. Called again
     * whenever Bluetooth comes on or the permission was given; harmless
     * when it already listens.
     */
    synchronized void listenOnBluetooth() {
        if (bluetoothServer != null || !bluetoothAllowed()) {
            return;
        }
        BluetoothManager manager = getSystemService(BluetoothManager.class);
        BluetoothAdapter adapter = manager == null ? null : manager.getAdapter();
        if (adapter == null || !adapter.isEnabled()) {
            return;
        }
        final BluetoothServerSocket server;
        try {
            // Only paired devices get through, and Bluetooth encrypts;
            // the trust of StarSync is decided above that, as over USB.
            server = adapter.listenUsingRfcommWithServiceRecord("StarSync", BLUETOOTH);
        } catch (IOException | SecurityException e) {
            android.util.Log.w("StarSync", "no Bluetooth service: " + e);
            return;
        }
        bluetoothServer = server;
        Thread t = new Thread(() -> {
            try {
                while (true) {
                    BluetoothSocket socket = server.accept();
                    try {
                        TlsStream tls = new TlsStream(identity.engine(), socket.getInputStream(), socket.getOutputStream());
                        Thread s = new Thread(new Session(this, identity, tls, "bluetooth"), "starsync-session");
                        s.setDaemon(true);
                        s.start();
                    } catch (java.security.GeneralSecurityException e) {
                        socket.close();
                    }
                }
            } catch (IOException e) {
                // Bluetooth was switched off, or the service ends.
            }
            synchronized (SyncService.this) {
                if (bluetoothServer == server) {
                    bluetoothServer = null;
                }
            }
        }, "starsync-bluetooth");
        t.setDaemon(true);
        t.start();
        changed();
    }

    /** The connection the screen talks about: the newest one. */
    Session session() {
        return sessions.isEmpty() ? null : sessions.get(sessions.size() - 1);
    }

    Identity identity() {
        return identity;
    }

    void joined(Session s) {
        // One connection per computer. The cable wins over Bluetooth: it
        // can do more. Otherwise an older one is a leftover.
        for (Session old : sessions) {
            if (!old.peerFingerprint.equals(s.peerFingerprint)) {
                continue;
            }
            if (old.transport.equals("usb") && !s.transport.equals("usb") && !old.closed) {
                s.close();
                return;
            }
            old.close();
        }
        sessions.add(s);
        if (s.trusted()) {
            // Says so on every connection; the computer does the same.
            s.pair();
        }
        changed();
    }

    void left(Session s) {
        sessions.remove(s);
        if (sessions.isEmpty()) {
            getSystemService(NotificationManager.class).cancel(ID_PAIR);
            mediaFromComputer("", "", "", false);
        }
        changed();
    }

    void paired(Session s) {
        getSystemService(NotificationManager.class).cancel(ID_PAIR);
        sendState(s);
    }

    void changed() {
        getSystemService(NotificationManager.class).notify(ID_STATUS, status());
        Runnable l = listener;
        if (l != null) {
            l.run();
        }
    }

    /** Everything a computer wants to know right after it is trusted. */
    void sendState(Session s) {
        if (!s.paired()) {
            return;
        }
        sendBattery(s);
        NotificationWatcher.resend();
    }

    private Notification.Builder builder(String channel) {
        Intent open = new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return new Notification.Builder(this, channel)
                .setSmallIcon(R.drawable.ic_stat)
                .setColor(0xFFFF3D81)
                .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE));
    }

    private Notification status() {
        Session s = session();
        String text = s == null ? getString(R.string.status_waiting)
                : s.paired() ? getString(R.string.status_connected, s.peerName)
                : getString(R.string.status_unpaired, s.peerName);
        return builder(STATUS).setContentTitle(getString(R.string.app_name)).setContentText(text).setOngoing(true).build();
    }

    private PendingIntent action(String action) {
        return PendingIntent.getService(this, action.hashCode(), new Intent(this, SyncService.class).setAction(action), PendingIntent.FLAG_IMMUTABLE);
    }

    void askToPair(Session s) {
        Notification n = builder(EVENTS)
                .setContentTitle(getString(R.string.pair_title, s.peerName))
                .setContentText(getString(R.string.pair_text, spaced(s.code)))
                .addAction(new Notification.Action.Builder(null, getString(R.string.pair_yes), action(ACTION_PAIR)).build())
                .addAction(new Notification.Action.Builder(null, getString(R.string.pair_no), action(ACTION_REJECT)).build())
                .setAutoCancel(true)
                .build();
        getSystemService(NotificationManager.class).notify(ID_PAIR, n);
        changed();
    }

    static String spaced(String code) {
        return code.length() == 6 ? code.substring(0, 3) + " " + code.substring(3) : code;
    }

    // --- what goes to the computers ---

    void broadcast(JSONObject m) {
        for (Session s : sessions) {
            if (s.paired()) {
                s.send(m);
            }
        }
    }

    boolean connected() {
        for (Session s : sessions) {
            if (s.paired()) {
                return true;
            }
        }
        return false;
    }

    private final BroadcastReceiver power = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            int level = i.getIntExtra(BatteryManager.EXTRA_LEVEL, -1);
            int scale = i.getIntExtra(BatteryManager.EXTRA_SCALE, 100);
            int plugged = i.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0);
            int percent = level < 0 || scale <= 0 ? -1 : level * 100 / scale;
            if (percent != battery || (plugged != 0) != charging) {
                battery = percent;
                charging = plugged != 0;
                for (Session s : sessions) {
                    sendBattery(s);
                }
            }
        }
    };

    private void sendBattery(Session s) {
        if (battery < 0 || !s.paired()) {
            return;
        }
        try {
            s.send(Session.message("battery").put("level", battery).put("charging", charging));
        } catch (JSONException ignored) {
        }
    }

    /** Sends the text on the clipboard of the phone; false if there is none. */
    boolean sendClipboard() {
        ClipboardManager cm = getSystemService(ClipboardManager.class);
        ClipData clip = cm.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) {
            return false;
        }
        CharSequence text = clip.getItemAt(0).coerceToText(this);
        if (text == null || text.length() == 0 || text.toString().equals(lastFromComputer)) {
            return false;
        }
        return sendText(text.toString());
    }

    boolean sendText(String text) {
        if (!connected()) {
            return false;
        }
        try {
            broadcast(Session.message("clipboard").put("text", Session.clip(text, 512 * 1024)));
        } catch (JSONException e) {
            return false;
        }
        return true;
    }

    // --- what comes from a computer ---

    void clipboardFromComputer(String text) {
        lastFromComputer = text;
        getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("StarSync", text));
    }

    void linkFromComputer(String url) {
        Uri uri = Uri.parse(url);
        String scheme = uri.getScheme();
        if (!"http".equals(scheme) && !"https".equals(scheme)) {
            return;
        }
        Intent open = new Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        Notification n = builder(EVENTS)
                .setContentTitle(getString(R.string.link_title))
                .setContentText(url)
                .setContentIntent(PendingIntent.getActivity(this, 1, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT))
                .setAutoCancel(true)
                .build();
        getSystemService(NotificationManager.class).notify(ID_LINK, n);
    }

    void fileArrived(String name, Uri uri) {
        Intent open = new Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
        Notification n = builder(EVENTS)
                .setContentTitle(getString(R.string.file_title))
                .setContentText(name)
                .setContentIntent(PendingIntent.getActivity(this, 2, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT))
                .setAutoCancel(true)
                .build();
        getSystemService(NotificationManager.class).notify(ID_FILE, n);
    }

    // --- what plays on the computer ---

    volatile String mediaTitle = "";
    volatile String mediaArtist = "";
    volatile String mediaPlayer = "";
    volatile boolean mediaPlaying;

    /** Shows what plays on the computer, with buttons to steer it. */
    void mediaFromComputer(String player, String title, String artist, boolean playing) {
        mediaPlayer = player;
        mediaTitle = title;
        mediaArtist = artist;
        mediaPlaying = playing;
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (title.isEmpty()) {
            nm.cancel(ID_MEDIA);
        } else {
            Notification n = builder(MEDIA)
                    .setContentTitle(title)
                    .setContentText(artist.isEmpty() ? getString(R.string.media_on_computer) : artist)
                    .setSubText(getString(R.string.media_on_computer))
                    .addAction(new Notification.Action.Builder(null, getString(R.string.media_previous), action(ACTION_MEDIA + "previous")).build())
                    .addAction(new Notification.Action.Builder(null, getString(playing ? R.string.media_pause : R.string.media_play), action(ACTION_MEDIA + "play_pause")).build())
                    .addAction(new Notification.Action.Builder(null, getString(R.string.media_next), action(ACTION_MEDIA + "next")).build())
                    .setOnlyAlertOnce(true)
                    .setOngoing(playing)
                    .build();
            nm.notify(ID_MEDIA, n);
        }
        Runnable l = listener;
        if (l != null) {
            l.run();
        }
    }

    /** Asks the computer to pause, resume or skip. */
    void media(String what) {
        try {
            broadcast(Session.message("media_do").put("action", what));
        } catch (JSONException ignored) {
        }
    }

    /** Makes the phone heard so it can be found, until someone stops it. */
    synchronized void ring(boolean on) {
        AudioManager am = getSystemService(AudioManager.class);
        if (!on) {
            if (ringer != null) {
                ringer.release();
                ringer = null;
            }
            if (volumeBefore >= 0) {
                am.setStreamVolume(AudioManager.STREAM_ALARM, volumeBefore, 0);
                volumeBefore = -1;
            }
            getSystemService(NotificationManager.class).cancel(ID_RING);
            return;
        }
        if (ringer != null) {
            return;
        }
        Uri sound = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_ALARM);
        if (sound == null) {
            sound = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE);
        }
        try {
            MediaPlayer p = new MediaPlayer();
            p.setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ALARM).build());
            p.setDataSource(this, sound);
            p.setLooping(true);
            p.prepare();
            volumeBefore = am.getStreamVolume(AudioManager.STREAM_ALARM);
            am.setStreamVolume(AudioManager.STREAM_ALARM, am.getStreamMaxVolume(AudioManager.STREAM_ALARM), 0);
            p.start();
            ringer = p;
        } catch (IOException | RuntimeException e) {
            android.util.Log.w("StarSync", "cannot ring: " + e);
        }
        Notification n = builder(EVENTS)
                .setContentTitle(getString(R.string.ring_title))
                .setContentText(getString(R.string.ring_text))
                .addAction(new Notification.Action.Builder(null, getString(R.string.ring_stop), action(ACTION_STOP_RING)).build())
                .setOngoing(true)
                .build();
        getSystemService(NotificationManager.class).notify(ID_RING, n);
    }
}
