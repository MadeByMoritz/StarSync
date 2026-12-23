// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.os.Looper;

import java.io.BufferedInputStream;
import java.io.BufferedReader;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;

/**
 * The part of the screen mirror that runs on the phone. The computer
 * starts it through the debugging bridge:
 *
 *   CLASSPATH=/data/local/tmp/starsync.apk app_process / \
 *       de.madebymoritz.starsync.mirror.Main SOCKET [max=N] [bitrate=N] [fps=N] [audio=0|1] [off=0|1]
 *
 * It reads one line from its input, a word only the computer knows, waits
 * on the local socket SOCKET for one connection that begins with that
 * word, and ends when that connection ends.
 */
public final class Main {
    private Main() {
    }

    private static int option(String[] args, String name, int fallback) {
        for (String a : args) {
            if (a.startsWith(name + "=")) {
                try {
                    return Integer.parseInt(a.substring(name.length() + 1));
                } catch (NumberFormatException e) {
                    return fallback;
                }
            }
        }
        return fallback;
    }

    public static void main(String[] args) throws Exception {
        if (args.length < 1) {
            System.err.println("starsync-mirror: no socket named");
            System.exit(2);
        }
        String word = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.US_ASCII)).readLine();
        if (word == null || word.length() < 16) {
            System.err.println("starsync-mirror: no word given");
            System.exit(2);
        }
        Looper.prepareMainLooper();
        LocalServerSocket server = new LocalServerSocket(args[0]);
        System.out.println("ready");
        System.out.flush();
        final LocalSocket socket = server.accept();
        server.close();
        int uid = socket.getPeerCredentials().getUid();
        final DataInputStream in = new DataInputStream(new BufferedInputStream(socket.getInputStream()));
        byte[] said = new byte[word.length()];
        in.readFully(said);
        if ((uid != 2000 && uid != 0) || !MessageDigest.isEqual(said, word.getBytes(StandardCharsets.US_ASCII))) {
            socket.close();
            System.exit(3);
        }
        final Wire wire = new Wire(socket.getOutputStream());
        final Video video = new Video(wire, option(args, "max", 1600), option(args, "bitrate", 8_000_000), option(args, "fps", 60));
        final Input input = new Input(video, wire);
        final Audio audio = option(args, "audio", 1) != 0 && Shell.sdk() >= 30
                ? new Audio(wire, () -> input.handle(packet(Wire.COMMAND, new byte[] {1})))
                : null;
        final boolean dark = option(args, "off", 0) != 0;
        input.handle(packet(Wire.COMMAND, new byte[] {7}));
        Thread v = new Thread(video, "video");
        v.start();
        final Lock lock = new Lock(wire);
        new Thread(lock, "lock").start();
        if (audio != null) {
            new Thread(audio, "audio").start();
        }
        if (dark) {
            Screen.power(false);
        }
        Thread reader = new Thread(() -> {
            try {
                while (true) {
                    input.handle(Wire.read(in));
                }
            } catch (IOException e) {
                // The computer closed the connection.
            }
            video.stop();
            lock.stop();
            if (audio != null) {
                audio.stop();
            }
            if (dark) {
                Screen.power(true);
            }
            try {
                socket.close();
            } catch (IOException ignored) {
            }
            System.exit(0);
        }, "control");
        reader.start();
        // The encoder ending on its own (an error) ends everything too.
        new Thread(() -> {
            try {
                v.join();
                socket.shutdownInput();
            } catch (InterruptedException | IOException ignored) {
            }
        }, "watch").start();
        Looper.loop();
    }

    private static Wire.Packet packet(int kind, byte[] data) {
        Wire.Packet p = new Wire.Packet();
        p.kind = kind;
        p.data = data;
        return p;
    }
}
