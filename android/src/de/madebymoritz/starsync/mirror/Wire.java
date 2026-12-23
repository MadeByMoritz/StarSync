// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import java.io.DataInputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.ByteBuffer;

/**
 * The packets of the mirror: one byte of kind, four bytes of length (big
 * endian), then the payload. See docs/MIRROR.md for every kind.
 */
final class Wire {
    // To the computer.
    static final int INFO = 1;
    static final int VIDEO = 2;
    static final int AUDIO = 3;
    static final int CLIPBOARD = 4;
    /** One byte: bit 0 the phone is locked, bit 1 its screen is on. */
    static final int STATE = 5;
    // To the phone.
    static final int TOUCH = 1;
    static final int KEY = 2;
    static final int TEXT = 3;
    static final int SCROLL = 4;
    static final int COMMAND = 5;
    static final int SET_CLIPBOARD = 6;
    static final int KEYFRAME = 7;

    static final int LIMIT = 4 << 20;

    private final OutputStream out;

    Wire(OutputStream out) {
        this.out = out;
    }

    /** One packet from {@code head} followed by what is left in {@code body}. */
    synchronized void send(int kind, byte[] head, ByteBuffer body) throws IOException {
        int extra = body == null ? 0 : body.remaining();
        int length = head.length + extra;
        byte[] all = new byte[5 + length];
        all[0] = (byte) kind;
        all[1] = (byte) (length >>> 24);
        all[2] = (byte) (length >>> 16);
        all[3] = (byte) (length >>> 8);
        all[4] = (byte) length;
        System.arraycopy(head, 0, all, 5, head.length);
        if (body != null) {
            body.get(all, 5 + head.length, extra);
        }
        out.write(all);
        out.flush();
    }

    static final class Packet {
        int kind;
        byte[] data;
    }

    static Packet read(DataInputStream in) throws IOException {
        Packet p = new Packet();
        p.kind = in.readUnsignedByte();
        int length = in.readInt();
        if (length < 0 || length > LIMIT) {
            throw new IOException("packet of " + length + " bytes");
        }
        p.data = new byte[length];
        in.readFully(p.data);
        return p;
    }
}
