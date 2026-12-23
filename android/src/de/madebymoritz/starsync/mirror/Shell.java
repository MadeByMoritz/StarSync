// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import android.content.AttributionSource;
import android.content.Context;
import android.content.ContextWrapper;
import android.os.Build;
import android.os.IBinder;
import android.os.Looper;
import android.os.Process;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;

/**
 * The mirror runs as the shell of the debugging bridge, outside of any
 * app. This gives it what an app gets from the system on its own: a
 * context that names the shell as the caller, and the services by name.
 * Much of it is not part of the public interface of Android, so every
 * step is looked up at run time and may be missing on a given version.
 */
final class Shell {
    static final String PACKAGE = "com.android.shell";

    private static Context context;

    private Shell() {
    }

    /** A context whose calls count as calls of the shell. */
    static synchronized Context context() throws ReflectiveOperationException {
        if (context == null) {
            if (Looper.getMainLooper() == null) {
                Looper.prepareMainLooper();
            }
            Class<?> threadClass = Class.forName("android.app.ActivityThread");
            Constructor<?> make = threadClass.getDeclaredConstructor();
            make.setAccessible(true);
            Object thread = make.newInstance();
            Method system = threadClass.getDeclaredMethod("getSystemContext");
            system.setAccessible(true);
            context = new AsShell((Context) system.invoke(thread));
        }
        return context;
    }

    private static final class AsShell extends ContextWrapper {
        AsShell(Context base) {
            super(base);
        }

        @Override
        public String getPackageName() {
            return PACKAGE;
        }

        @Override
        public String getOpPackageName() {
            return PACKAGE;
        }

        @Override
        public Context getApplicationContext() {
            return this;
        }

        @Override
        public AttributionSource getAttributionSource() {
            return new AttributionSource.Builder(Process.myUid()).setPackageName(PACKAGE).build();
        }

        @Override
        public int getDeviceId() {
            return 0;
        }
    }

    static IBinder service(String name) throws ReflectiveOperationException {
        Method get = Class.forName("android.os.ServiceManager").getDeclaredMethod("getService", String.class);
        return (IBinder) get.invoke(null, name);
    }

    /** The interface of a system service, made from its binder. */
    static Object stub(String service, String type) throws ReflectiveOperationException {
        Method as = Class.forName(type + "$Stub").getMethod("asInterface", IBinder.class);
        return as.invoke(null, service(service));
    }

    static int sdk() {
        return Build.VERSION.SDK_INT;
    }
}
