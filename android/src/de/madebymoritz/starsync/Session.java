// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.provider.MediaStore;
import android.provider.OpenableColumns;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.util.HashMap;
import java.util.Map;

import org.json.JSONException;
import org.json.JSONObject;

/** One connection to a computer, from the handshake to its end. */
final class Session implements Runnable {
    /** Version of the messages; a computer with another one is turned away. */
    static final int VERSION = 1;

    private final SyncService service;
    private final Identity identity;
    private final TlsStream tls;
    private final Frames frames;
    final String transport;

    volatile String peerFingerprint = "";
    volatile String peerName = "";
    volatile String code = "";
    /** The user here said yes to pairing. */
    volatile boolean wanted;
    /** The computer said yes to pairing. */
    volatile boolean offered;
    volatile boolean closed;

    private static final class Incoming {
        Uri uri;
        OutputStream out;
        MessageDigest digest;
        long left;
        String name;
    }

    private final Map<Integer, Incoming> incoming = new HashMap<>();
    private int nextTransfer = 1;

    Session(SyncService service, Identity identity, TlsStream tls, String transport) {
        this.service = service;
        this.identity = identity;
        this.tls = tls;
        this.frames = new Frames(tls);
        this.transport = transport;
    }

    /** This phone trusts the computer. */
    boolean trusted() {
        return !peerFingerprint.isEmpty() && identity.isPaired(peerFingerprint);
    }

    /** Both sides trust each other; only then anything is exchanged. */
    boolean paired() {
        return trusted() && offered;
    }

    @Override
    public void run() {
        try {
            tls.handshake();
            String own = identity.fingerprint();
            peerFingerprint = Identity.fingerprint(tls.peer());
            code = Identity.code(own, peerFingerprint);
            send(message("hello").put("v", VERSION).put("id", identity.id()).put("name", identity.name()).put("kind", "phone"));
            Frames.Frame first = frames.read();
            if (first.message == null || !"hello".equals(first.message.optString("t")) || first.message.optInt("v") != VERSION) {
                throw new IOException("no greeting of version " + VERSION);
            }
            peerName = clip(first.message.optString("name", "?"), 80);
            service.joined(this);
            while (true) {
                Frames.Frame f = frames.read();
                if (f.message != null) {
                    handle(f.message);
                } else {
                    chunk(f.transfer, f.data);
                }
            }
        } catch (IOException | GeneralSecurityException | JSONException | RuntimeException e) {
            android.util.Log.i("StarSync", "connection ended: " + e);
        } finally {
            close();
            service.left(this);
        }
    }

    static JSONObject message(String type) throws JSONException {
        return new JSONObject().put("t", type);
    }

    static String clip(String s, int max) {
        return s.length() <= max ? s : s.substring(0, max);
    }

    /** Sends unless the connection is gone; never throws into its caller. */
    boolean send(JSONObject m) {
        if (closed) {
            return false;
        }
        try {
            frames.send(m);
            return true;
        } catch (IOException e) {
            close();
            return false;
        }
    }

    void close() {
        if (closed) {
            return;
        }
        closed = true;
        tls.close();
        synchronized (incoming) {
            for (Incoming i : incoming.values()) {
                discard(i);
            }
            incoming.clear();
        }
    }

    // --- pairing ---

    /** The user here wants this computer, or agrees to its request. */
    void pair() {
        wanted = true;
        try {
            send(message("pair"));
        } catch (JSONException ignored) {
        }
        settle();
    }

    void unpair() {
        wanted = false;
        offered = false;
        identity.unpair(peerFingerprint);
        try {
            send(message("unpair"));
        } catch (JSONException ignored) {
        }
        service.changed();
    }

    private void settle() {
        if (wanted && offered) {
            if (!trusted()) {
                identity.pair(peerFingerprint, peerName);
            }
            service.paired(this);
        }
        service.changed();
    }

    // --- what the computer says ---

    private void handle(JSONObject m) throws JSONException, IOException {
        String t = m.optString("t");
        switch (t) {
            case "pair":
                offered = true;
                settle();
                if (!wanted) {
                    service.askToPair(this);
                }
                return;
            case "unpair":
                wanted = false;
                offered = false;
                identity.unpair(peerFingerprint);
                service.changed();
                return;
            case "ping":
                send(message("pong"));
                return;
            default:
        }
        if (!paired()) {
            // Nothing else is heard from a computer that is not trusted.
            return;
        }
        switch (t) {
            case "clipboard":
                service.clipboardFromComputer(clip(m.optString("text"), 512 * 1024));
                break;
            case "ring":
                service.ring(m.optBoolean("on"));
                break;
            case "dismiss":
                NotificationWatcher.dismiss(m.optString("key"));
                break;
            case "url":
                service.linkFromComputer(clip(m.optString("url"), 4096));
                break;
            case "file":
                open(m.getInt("id"), m.optString("name"), m.optLong("size", -1));
                break;
            case "file_end":
                finish(m.getInt("id"), m.optString("sha256"));
                break;
            case "file_cancel":
                synchronized (incoming) {
                    discard(incoming.remove(m.getInt("id")));
                }
                break;
            case "media":
                service.mediaFromComputer(clip(m.optString("player"), 100), clip(m.optString("title"), 200),
                        clip(m.optString("artist"), 200), m.optBoolean("playing"));
                break;
            case "sync":
                service.sendState(this);
                break;
            default:
        }
    }

    // --- files from the computer ---

    /** Only the last part of a path, without anything that steers. */
    static String safeName(String name) {
        String n = name.replace('\\', '/');
        n = n.substring(n.lastIndexOf('/') + 1).replaceAll("[\\p{Cntrl}]", "").trim();
        while (n.startsWith(".")) {
            n = n.substring(1);
        }
        return n.isEmpty() ? "Datei" : clip(n, 120);
    }

    private void open(int id, String name, long size) throws JSONException {
        Incoming i = new Incoming();
        i.name = safeName(name);
        i.left = size;
        try {
            if (size < 0 || size > 8L * 1024 * 1024 * 1024) {
                throw new IOException("size");
            }
            ContentValues v = new ContentValues();
            v.put(MediaStore.Downloads.DISPLAY_NAME, i.name);
            v.put(MediaStore.Downloads.RELATIVE_PATH, "Download/StarSync");
            v.put(MediaStore.Downloads.IS_PENDING, 1);
            ContentResolver r = service.getContentResolver();
            i.uri = r.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v);
            if (i.uri == null) {
                throw new IOException("no place");
            }
            i.out = r.openOutputStream(i.uri);
            i.digest = MessageDigest.getInstance("SHA-256");
            synchronized (incoming) {
                incoming.put(id, i);
            }
        } catch (IOException | GeneralSecurityException | RuntimeException e) {
            discard(i);
            send(message("file_err").put("id", id).put("why", "write"));
        }
    }

    private void chunk(int id, byte[] data) throws JSONException {
        Incoming i;
        synchronized (incoming) {
            i = incoming.get(id);
        }
        if (i == null || !paired()) {
            return;
        }
        try {
            if (data.length > i.left) {
                throw new IOException("longer than announced");
            }
            i.out.write(data);
            i.digest.update(data);
            i.left -= data.length;
        } catch (IOException e) {
            synchronized (incoming) {
                incoming.remove(id);
            }
            discard(i);
            send(message("file_err").put("id", id).put("why", "write"));
        }
    }

    private void finish(int id, String sha256) throws JSONException {
        Incoming i;
        synchronized (incoming) {
            i = incoming.remove(id);
        }
        if (i == null) {
            return;
        }
        boolean good = false;
        try {
            i.out.close();
            i.out = null;
            good = i.left == 0 && hex(i.digest.digest()).equalsIgnoreCase(sha256);
            if (good) {
                ContentValues v = new ContentValues();
                v.put(MediaStore.Downloads.IS_PENDING, 0);
                service.getContentResolver().update(i.uri, v, null, null);
            }
        } catch (IOException | RuntimeException e) {
            good = false;
        }
        if (good) {
            send(message("file_ok").put("id", id));
            service.fileArrived(i.name, i.uri);
        } else {
            discard(i);
            send(message("file_err").put("id", id).put("why", "checksum"));
        }
    }

    private void discard(Incoming i) {
        if (i == null) {
            return;
        }
        try {
            if (i.out != null) {
                i.out.close();
            }
        } catch (IOException ignored) {
        }
        if (i.uri != null) {
            try {
                service.getContentResolver().delete(i.uri, null, null);
            } catch (RuntimeException ignored) {
            }
        }
    }

    static String hex(byte[] d) {
        StringBuilder s = new StringBuilder();
        for (byte b : d) {
            s.append(Character.forDigit((b >> 4) & 15, 16)).append(Character.forDigit(b & 15, 16));
        }
        return s.toString();
    }

    // --- files to the computer ---

    /** Sends what {@code uri} names; true when the computer has it whole. */
    boolean sendFile(Uri uri) {
        if (!paired() || closed) {
            return false;
        }
        ContentResolver r = service.getContentResolver();
        String name = "Datei";
        long size = -1;
        try (Cursor c = r.query(uri, new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                if (!c.isNull(0)) {
                    name = c.getString(0);
                }
                if (!c.isNull(1)) {
                    size = c.getLong(1);
                }
            }
        } catch (RuntimeException ignored) {
        }
        int id;
        synchronized (this) {
            id = nextTransfer++;
        }
        try (InputStream in = r.openInputStream(uri)) {
            if (in == null) {
                return false;
            }
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            frames.send(message("file").put("id", id).put("name", safeName(name)).put("size", size));
            byte[] buffer = new byte[Frames.CHUNK_DATA];
            int n;
            while ((n = in.read(buffer)) > 0) {
                digest.update(buffer, 0, n);
                frames.chunk(id, buffer, n);
            }
            frames.send(message("file_end").put("id", id).put("sha256", hex(digest.digest())));
            return true;
        } catch (IOException | GeneralSecurityException | JSONException | RuntimeException e) {
            android.util.Log.w("StarSync", "file not sent: " + e);
            try {
                send(message("file_cancel").put("id", id));
            } catch (JSONException ignored) {
            }
            return false;
        }
    }
}
