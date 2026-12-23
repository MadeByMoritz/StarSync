// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;

import java.io.IOException;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;

/** Touches, keys and text from the computer, and the clipboard. */
final class Input {
    private static final int POINTERS = 10;

    private final Video video;
    private final Wire wire;
    private Object target;
    private Method inject;
    private ClipboardManager clipboard;
    private String lastSet;

    private long downTime;
    private final boolean[] down = new boolean[POINTERS];
    private final float[] px = new float[POINTERS];
    private final float[] py = new float[POINTERS];

    Input(Video video, Wire wire) {
        this.video = video;
        this.wire = wire;
        try {
            findInjector();
        } catch (ReflectiveOperationException | RuntimeException e) {
            System.err.println("starsync-mirror: no way to send input: " + e);
        }
        try {
            Context c = Shell.context();
            Constructor<ClipboardManager> make = ClipboardManager.class.getDeclaredConstructor(Context.class, Handler.class);
            make.setAccessible(true);
            clipboard = make.newInstance(c, new Handler(Looper.getMainLooper()));
            clipboard.addPrimaryClipChangedListener(this::clipboardChanged);
        } catch (ReflectiveOperationException | RuntimeException e) {
            System.err.println("starsync-mirror: no clipboard: " + e);
        }
    }

    /** Where events can be handed to the system differs between versions. */
    private void findInjector() throws ReflectiveOperationException {
        String[] owners = {"android.hardware.input.InputManagerGlobal", "android.hardware.input.InputManager"};
        ReflectiveOperationException last = null;
        for (String owner : owners) {
            try {
                Class<?> c = Class.forName(owner);
                Method get = c.getDeclaredMethod("getInstance");
                get.setAccessible(true);
                Object instance = get.invoke(null);
                Method m = c.getMethod("injectInputEvent", InputEvent.class, int.class);
                target = instance;
                inject = m;
                return;
            } catch (ReflectiveOperationException e) {
                last = e;
            }
        }
        throw last;
    }

    private void send(InputEvent e) {
        if (inject == null) {
            return;
        }
        try {
            // 0: do not wait until the event was handled.
            inject.invoke(target, e, 0);
        } catch (ReflectiveOperationException | RuntimeException x) {
            System.err.println("starsync-mirror: input: " + x + (x.getCause() == null ? "" : " / " + x.getCause()));
        }
    }

    void handle(Wire.Packet p) {
        ByteBuffer b = ByteBuffer.wrap(p.data);
        try {
            switch (p.kind) {
                case Wire.TOUCH:
                    touch(b.get() & 0xff, b.get() & 0xff, b.getShort() & 0xffff, b.getShort() & 0xffff, b.getShort() & 0xffff, b.getShort() & 0xffff);
                    break;
                case Wire.KEY:
                    key(b.get() == 0, b.getInt(), b.getInt(), b.get() & 0xff);
                    break;
                case Wire.TEXT:
                    text(new String(p.data, StandardCharsets.UTF_8));
                    break;
                case Wire.SCROLL:
                    scroll(b.getShort() & 0xffff, b.getShort() & 0xffff, b.getShort() & 0xffff, b.getShort() & 0xffff, b.getShort(), b.getShort());
                    break;
                case Wire.COMMAND:
                    command(b.get() & 0xff);
                    break;
                case Wire.SET_CLIPBOARD:
                    setClipboard(new String(p.data, 1, p.data.length - 1, StandardCharsets.UTF_8), p.data[0] != 0);
                    break;
                case Wire.KEYFRAME:
                    video.keyFrame();
                    break;
                default:
            }
        } catch (RuntimeException e) {
            // A packet that is too short or makes no sense is passed over.
        }
    }

    /** From the picture the computer shows to the display of the phone. */
    private float mapX(int x, int w) {
        return w <= 0 ? 0 : (float) x * video.deviceWidth / w;
    }

    private float mapY(int y, int h) {
        return h <= 0 ? 0 : (float) y * video.deviceHeight / h;
    }

    private void touch(int action, int id, int x, int y, int w, int h) {
        if (id >= POINTERS) {
            return;
        }
        long now = SystemClock.uptimeMillis();
        int before = 0;
        for (boolean d : down) {
            before += d ? 1 : 0;
        }
        px[id] = mapX(x, w);
        py[id] = mapY(y, h);
        int masked;
        if (action == 0) {
            if (down[id]) {
                return;
            }
            down[id] = true;
            if (before == 0) {
                downTime = now;
            }
            masked = before == 0 ? MotionEvent.ACTION_DOWN : MotionEvent.ACTION_POINTER_DOWN;
        } else if (action == 1 || action == 3) {
            if (!down[id]) {
                return;
            }
            masked = action == 3 ? MotionEvent.ACTION_CANCEL : before == 1 ? MotionEvent.ACTION_UP : MotionEvent.ACTION_POINTER_UP;
        } else {
            if (!down[id]) {
                return;
            }
            masked = MotionEvent.ACTION_MOVE;
        }
        int count = 0;
        int index = 0;
        MotionEvent.PointerProperties[] props = new MotionEvent.PointerProperties[POINTERS];
        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[POINTERS];
        for (int i = 0; i < POINTERS; i++) {
            if (!down[i]) {
                continue;
            }
            if (i == id) {
                index = count;
            }
            props[count] = new MotionEvent.PointerProperties();
            props[count].id = i;
            props[count].toolType = MotionEvent.TOOL_TYPE_FINGER;
            coords[count] = new MotionEvent.PointerCoords();
            coords[count].x = px[i];
            coords[count].y = py[i];
            coords[count].pressure = (i == id && masked != MotionEvent.ACTION_MOVE && action != 0) ? 0f : 1f;
            coords[count].size = 1f;
            count++;
        }
        if (masked == MotionEvent.ACTION_POINTER_DOWN || masked == MotionEvent.ACTION_POINTER_UP) {
            masked |= index << MotionEvent.ACTION_POINTER_INDEX_SHIFT;
        }
        MotionEvent e = MotionEvent.obtain(downTime, now, masked, count, props, coords, 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0);
        send(e);
        e.recycle();
        if (action == 1) {
            down[id] = false;
        } else if (action == 3) {
            java.util.Arrays.fill(down, false);
        }
    }

    private void scroll(int x, int y, int w, int h, int dx, int dy) {
        long now = SystemClock.uptimeMillis();
        MotionEvent.PointerProperties[] props = {new MotionEvent.PointerProperties()};
        props[0].id = 0;
        props[0].toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords[] coords = {new MotionEvent.PointerCoords()};
        coords[0].x = mapX(x, w);
        coords[0].y = mapY(y, h);
        coords[0].setAxisValue(MotionEvent.AXIS_HSCROLL, dx / 120f);
        coords[0].setAxisValue(MotionEvent.AXIS_VSCROLL, dy / 120f);
        MotionEvent e = MotionEvent.obtain(now, now, MotionEvent.ACTION_SCROLL, 1, props, coords, 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0);
        send(e);
        e.recycle();
    }

    private void key(boolean press, int code, int meta, int repeat) {
        long now = SystemClock.uptimeMillis();
        send(new KeyEvent(now, now, press ? KeyEvent.ACTION_DOWN : KeyEvent.ACTION_UP, code, repeat, meta,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD));
    }

    private void tap(int code) {
        key(true, code, 0, 0);
        key(false, code, 0, 0);
    }

    private void text(String s) {
        KeyEvent[] events = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD).getEvents(s.toCharArray());
        if (events != null) {
            for (KeyEvent e : events) {
                send(e);
            }
        } else {
            // Characters no key produces go in through the clipboard.
            setClipboard(s, true);
        }
    }

    private void command(int which) {
        switch (which) {
            case 1: tap(KeyEvent.KEYCODE_BACK); break;
            case 2: tap(KeyEvent.KEYCODE_HOME); break;
            case 3: tap(KeyEvent.KEYCODE_APP_SWITCH); break;
            case 4: tap(KeyEvent.KEYCODE_POWER); break;
            case 5: tap(KeyEvent.KEYCODE_VOLUME_UP); break;
            case 6: tap(KeyEvent.KEYCODE_VOLUME_DOWN); break;
            case 7: tap(KeyEvent.KEYCODE_WAKEUP); break;
            case 8: tap(KeyEvent.KEYCODE_MENU); break;
            case 9: Screen.power(false); break;
            case 10: Screen.power(true); break;
            case 11: panel(true); break;
            case 12: panel(false); break;
            default:
        }
    }

    /** Pulls the notifications down, or puts them away. */
    private static void panel(boolean open) {
        try {
            Object bar = Shell.stub("statusbar", "com.android.internal.statusbar.IStatusBarService");
            bar.getClass().getMethod(open ? "expandNotificationsPanel" : "collapsePanels").invoke(bar);
        } catch (ReflectiveOperationException | RuntimeException e) {
            System.err.println("starsync-mirror: panel: " + e);
        }
    }

    private void setClipboard(String s, boolean paste) {
        if (clipboard == null) {
            return;
        }
        lastSet = s;
        try {
            clipboard.setPrimaryClip(ClipData.newPlainText("StarSync", s));
            if (paste) {
                tap(KeyEvent.KEYCODE_PASTE);
            }
        } catch (RuntimeException e) {
            System.err.println("starsync-mirror: clipboard: " + e);
        }
    }

    private void clipboardChanged() {
        try {
            ClipData clip = clipboard.getPrimaryClip();
            if (clip == null || clip.getItemCount() == 0) {
                return;
            }
            CharSequence text = clip.getItemAt(0).getText();
            if (text == null || text.length() == 0 || text.toString().equals(lastSet)) {
                return;
            }
            byte[] bytes = text.toString().getBytes(StandardCharsets.UTF_8);
            if (bytes.length <= 512 * 1024) {
                wire.send(Wire.CLIPBOARD, bytes, null);
            }
        } catch (IOException | RuntimeException e) {
            // Gone, or not allowed to read right now.
        }
    }
}
