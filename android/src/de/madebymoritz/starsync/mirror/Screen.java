// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import android.graphics.Rect;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.os.IBinder;
import android.view.Surface;

import java.lang.reflect.Field;
import java.lang.reflect.Method;

/** The built-in display: its size, a copy of its picture, its power. */
final class Screen {
    int width;
    int height;
    int rotation;

    private static Class<?> displayControl;

    private VirtualDisplay copy;
    private IBinder legacyCopy;

    /** Reads size and rotation as they are right now. */
    void measure() throws ReflectiveOperationException {
        Class<?> global = Class.forName("android.hardware.display.DisplayManagerGlobal");
        Object dm = global.getMethod("getInstance").invoke(null);
        Object info = global.getMethod("getDisplayInfo", int.class).invoke(dm, 0);
        Class<?> c = info.getClass();
        width = c.getField("logicalWidth").getInt(info);
        height = c.getField("logicalHeight").getInt(info);
        rotation = c.getField("rotation").getInt(info);
    }

    /** Sends what the display shows into {@code surface}, scaled to w × h. */
    void copyInto(Surface surface, int w, int h) throws ReflectiveOperationException {
        release();
        try {
            // Android 14 and later: a display that mirrors display 0.
            Method make = DisplayManager.class.getMethod("createVirtualDisplay", String.class, int.class, int.class, int.class, Surface.class);
            copy = (VirtualDisplay) make.invoke(null, "starsync", w, h, 0, surface);
            return;
        } catch (NoSuchMethodException older) {
            // Before that the compositor is asked directly.
        }
        Class<?> sc = Class.forName("android.view.SurfaceControl");
        Method create = sc.getMethod("createDisplay", String.class, boolean.class);
        // Up to Android 11 a program started over the debugging bridge may
        // copy protected pages too (the page where the PIN is typed, apps
        // that forbid screenshots). Later versions answer with nothing.
        legacyCopy = Shell.sdk() <= 30 ? (IBinder) create.invoke(null, "starsync", true) : null;
        if (legacyCopy == null) {
            legacyCopy = (IBinder) create.invoke(null, "starsync", false);
        }
        int stack = layerStack();
        sc.getMethod("openTransaction").invoke(null);
        try {
            sc.getMethod("setDisplaySurface", IBinder.class, Surface.class).invoke(null, legacyCopy, surface);
            sc.getMethod("setDisplayProjection", IBinder.class, int.class, Rect.class, Rect.class)
                    .invoke(null, legacyCopy, 0, new Rect(0, 0, width, height), new Rect(0, 0, w, h));
            sc.getMethod("setDisplayLayerStack", IBinder.class, int.class).invoke(null, legacyCopy, stack);
        } finally {
            sc.getMethod("closeTransaction").invoke(null);
        }
    }

    private static int layerStack() throws ReflectiveOperationException {
        Class<?> global = Class.forName("android.hardware.display.DisplayManagerGlobal");
        Object dm = global.getMethod("getInstance").invoke(null);
        Object info = global.getMethod("getDisplayInfo", int.class).invoke(dm, 0);
        Field f = info.getClass().getField("layerStack");
        return f.getInt(info);
    }

    void release() {
        if (copy != null) {
            copy.release();
            copy = null;
        }
        if (legacyCopy != null) {
            try {
                Class.forName("android.view.SurfaceControl").getMethod("destroyDisplay", IBinder.class).invoke(null, legacyCopy);
            } catch (ReflectiveOperationException ignored) {
            }
            legacyCopy = null;
        }
    }

    /**
     * Switches the panel of the phone off or on while its picture keeps
     * coming. False when this version of Android offers no way.
     */
    static synchronized boolean power(boolean on) {
        try {
            Class<?> sc = Class.forName("android.view.SurfaceControl");
            IBinder token = null;
            if (Shell.sdk() >= 34) {
                // The tokens moved into the system server; its classes
                // and native part are loaded here to ask for them.
                // Loaded once: the native part belongs to one class loader.
                if (displayControl == null) {
                    Class<?> factory = Class.forName("com.android.internal.os.ClassLoaderFactory");
                    Method create = factory.getDeclaredMethod("createClassLoader", String.class, String.class, String.class,
                            ClassLoader.class, int.class, boolean.class, String.class);
                    ClassLoader loader = (ClassLoader) create.invoke(null, "/system/framework/services.jar", null, null,
                            ClassLoader.getSystemClassLoader(), 0, true, null);
                    Class<?> loaded = loader.loadClass("com.android.server.display.DisplayControl");
                    Method load = Runtime.class.getDeclaredMethod("loadLibrary0", Class.class, String.class);
                    load.setAccessible(true);
                    load.invoke(Runtime.getRuntime(), loaded, "android_servers");
                    displayControl = loaded;
                }
                Class<?> control = displayControl;
                long[] ids = (long[]) control.getMethod("getPhysicalDisplayIds").invoke(null);
                if (ids != null && ids.length > 0) {
                    token = (IBinder) control.getMethod("getPhysicalDisplayToken", long.class).invoke(null, ids[0]);
                }
            } else if (Shell.sdk() >= 29) {
                try {
                    token = (IBinder) sc.getMethod("getInternalDisplayToken").invoke(null);
                } catch (NoSuchMethodException e) {
                    long[] ids = (long[]) sc.getMethod("getPhysicalDisplayIds").invoke(null);
                    token = (IBinder) sc.getMethod("getPhysicalDisplayToken", long.class).invoke(null, ids[0]);
                }
            }
            if (token == null) {
                return false;
            }
            // 0 is off, 2 is on, as the compositor names the modes.
            sc.getMethod("setDisplayPowerMode", IBinder.class, int.class).invoke(null, token, on ? 2 : 0);
            return true;
        } catch (ReflectiveOperationException | RuntimeException | LinkageError e) {
            Throwable why = e.getCause() == null ? e : e.getCause();
            System.err.println("starsync-mirror: display power: " + why);
            return false;
        }
    }
}
