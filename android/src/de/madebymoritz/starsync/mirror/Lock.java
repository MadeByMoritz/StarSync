// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import java.io.IOException;
import java.lang.reflect.Method;

/**
 * Tells the computer whether the phone is locked and whether its screen is
 * on, at the start and whenever one of them changes.
 *
 * The computer needs this to explain a black picture: Android keeps the
 * page where the PIN is typed out of every copy of the screen that a
 * program without the rights of the system makes, and a screen that is off
 * is black as well.
 */
final class Lock implements Runnable {
    static final int LOCKED = 1;
    static final int AWAKE = 2;

    private final Wire wire;
    private volatile boolean stopped;

    Lock(Wire wire) {
        this.wire = wire;
    }

    void stop() {
        stopped = true;
    }

    @Override
    public void run() {
        Object windows;
        Object power;
        Method locked;
        Method awake;
        try {
            windows = Shell.stub("window", "android.view.IWindowManager");
            power = Shell.stub("power", "android.os.IPowerManager");
            locked = windows.getClass().getMethod("isKeyguardLocked");
            awake = power.getClass().getMethod("isInteractive");
        } catch (ReflectiveOperationException | RuntimeException e) {
            System.err.println("starsync-mirror: no lock state: " + e);
            return;
        }
        int last = -1;
        while (!stopped) {
            try {
                int now = (Boolean.TRUE.equals(locked.invoke(windows)) ? LOCKED : 0)
                        | (Boolean.TRUE.equals(awake.invoke(power)) ? AWAKE : 0);
                if (now != last) {
                    wire.send(Wire.STATE, new byte[] {(byte) now}, null);
                    last = now;
                }
                Thread.sleep(250);
            } catch (ReflectiveOperationException | RuntimeException e) {
                System.err.println("starsync-mirror: lock state: " + e);
                return;
            } catch (IOException | InterruptedException e) {
                return;
            }
        }
    }
}
