// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync;

import java.io.IOException;
import java.nio.charset.StandardCharsets;

import org.json.JSONException;
import org.json.JSONObject;

/**
 * The frames of StarSync inside TLS: four bytes of length (big endian), one
 * byte of kind, then the payload. Kind 0 is a message in JSON, kind 1 a
 * piece of a file: four bytes with the number of the transfer, then data.
 */
final class Frames {
    static final int MESSAGE = 0;
    static final int CHUNK = 1;
    /** Nothing larger is read: the other side is not trusted with memory. */
    static final int LIMIT = 1 << 20;
    /** Data of one piece of a file. */
    static final int CHUNK_DATA = 60 * 1024;

    static final class Frame {
        JSONObject message;
        int transfer;
        byte[] data;
    }

    private final TlsStream tls;
    private final Object writing = new Object();

    Frames(TlsStream tls) {
        this.tls = tls;
    }

    Frame read() throws IOException {
        byte[] head = new byte[5];
        tls.readFully(head, 0, 5);
        int length = ((head[0] & 0xff) << 24) | ((head[1] & 0xff) << 16) | ((head[2] & 0xff) << 8) | (head[3] & 0xff);
        if (length < 1 || length > LIMIT) {
            throw new IOException("frame of " + length + " bytes");
        }
        byte[] body = new byte[length - 1];
        tls.readFully(body, 0, body.length);
        Frame f = new Frame();
        if (head[4] == MESSAGE) {
            try {
                f.message = new JSONObject(new String(body, StandardCharsets.UTF_8));
            } catch (JSONException e) {
                throw new IOException("message is not JSON");
            }
        } else if (head[4] == CHUNK && body.length >= 4) {
            f.transfer = ((body[0] & 0xff) << 24) | ((body[1] & 0xff) << 16) | ((body[2] & 0xff) << 8) | (body[3] & 0xff);
            f.data = new byte[body.length - 4];
            System.arraycopy(body, 4, f.data, 0, f.data.length);
        } else {
            throw new IOException("frame of unknown kind " + head[4]);
        }
        return f;
    }

    void send(JSONObject message) throws IOException {
        byte[] body = message.toString().getBytes(StandardCharsets.UTF_8);
        write(MESSAGE, null, body, body.length);
    }

    void chunk(int transfer, byte[] data, int length) throws IOException {
        byte[] id = {(byte) (transfer >>> 24), (byte) (transfer >>> 16), (byte) (transfer >>> 8), (byte) transfer};
        write(CHUNK, id, data, length);
    }

    private void write(int kind, byte[] prefix, byte[] body, int bodyLength) throws IOException {
        int extra = prefix == null ? 0 : prefix.length;
        int length = 1 + extra + bodyLength;
        if (length > LIMIT) {
            throw new IOException("frame of " + length + " bytes");
        }
        byte[] all = new byte[4 + length];
        all[0] = (byte) (length >>> 24);
        all[1] = (byte) (length >>> 16);
        all[2] = (byte) (length >>> 8);
        all[3] = (byte) length;
        all[4] = (byte) kind;
        if (prefix != null) {
            System.arraycopy(prefix, 0, all, 5, extra);
        }
        System.arraycopy(body, 0, all, 5 + extra, bodyLength);
        synchronized (writing) {
            tls.write(all, 0, all.length);
        }
    }
}
