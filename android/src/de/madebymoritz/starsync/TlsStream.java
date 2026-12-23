// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync;

import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.security.cert.Certificate;

import javax.net.ssl.SSLEngine;
import javax.net.ssl.SSLEngineResult;
import javax.net.ssl.SSLEngineResult.HandshakeStatus;

/**
 * TLS over any pair of streams (a local socket through USB, a Bluetooth
 * socket). Reading belongs to one thread; writing may come from any.
 */
final class TlsStream {
    private final SSLEngine engine;
    private final InputStream in;
    private final OutputStream out;
    private final Object writing = new Object();
    /** Bytes from the peer that are not decrypted yet, ready to be read. */
    private ByteBuffer netIn;
    /** Decrypted bytes that were not handed out yet, ready to be read. */
    private ByteBuffer appIn;
    private final ByteBuffer netOut;
    private static final ByteBuffer NOTHING = ByteBuffer.allocate(0);

    TlsStream(SSLEngine engine, InputStream in, OutputStream out) {
        this.engine = engine;
        this.in = in;
        this.out = out;
        netIn = ByteBuffer.allocate(engine.getSession().getPacketBufferSize());
        netIn.flip();
        appIn = ByteBuffer.allocate(engine.getSession().getApplicationBufferSize());
        appIn.flip();
        netOut = ByteBuffer.allocate(engine.getSession().getPacketBufferSize());
    }

    void handshake() throws IOException {
        engine.beginHandshake();
        drive();
    }

    /** The certificate the other side showed in the handshake. */
    Certificate peer() throws IOException {
        return engine.getSession().getPeerCertificates()[0];
    }

    private void drive() throws IOException {
        while (true) {
            HandshakeStatus s = engine.getHandshakeStatus();
            switch (s) {
                case NEED_WRAP:
                    wrap(NOTHING);
                    break;
                case NEED_TASK:
                    Runnable task;
                    while ((task = engine.getDelegatedTask()) != null) {
                        task.run();
                    }
                    break;
                case FINISHED:
                case NOT_HANDSHAKING:
                    return;
                default:
                    if (!unwrap()) {
                        throw new EOFException("closed during the handshake");
                    }
            }
        }
    }

    private void wrap(ByteBuffer from) throws IOException {
        synchronized (writing) {
            do {
                netOut.clear();
                SSLEngineResult r = engine.wrap(from, netOut);
                if (r.getStatus() == SSLEngineResult.Status.CLOSED) {
                    throw new EOFException("closed");
                }
                if (r.getStatus() != SSLEngineResult.Status.OK) {
                    throw new IOException("wrap: " + r.getStatus());
                }
                out.write(netOut.array(), 0, netOut.position());
            } while (from.hasRemaining());
            out.flush();
        }
    }

    /** Decrypts one record, reading more from the peer when needed. */
    private boolean unwrap() throws IOException {
        while (true) {
            appIn.compact();
            SSLEngineResult r = engine.unwrap(netIn, appIn);
            appIn.flip();
            switch (r.getStatus()) {
                case OK:
                    return true;
                case CLOSED:
                    return false;
                case BUFFER_OVERFLOW:
                    ByteBuffer larger = ByteBuffer.allocate(appIn.capacity() * 2);
                    larger.put(appIn);
                    larger.flip();
                    appIn = larger;
                    break;
                default:
                    netIn.compact();
                    if (!netIn.hasRemaining()) {
                        ByteBuffer more = ByteBuffer.allocate(netIn.capacity() * 2);
                        netIn.flip();
                        more.put(netIn);
                        netIn = more;
                    }
                    int n = in.read(netIn.array(), netIn.position(), netIn.remaining());
                    if (n < 0) {
                        netIn.flip();
                        return false;
                    }
                    netIn.position(netIn.position() + n);
                    netIn.flip();
            }
        }
    }

    /** Fills {@code to} completely. */
    void readFully(byte[] to, int offset, int length) throws IOException {
        while (length > 0) {
            while (!appIn.hasRemaining()) {
                if (!unwrap()) {
                    throw new EOFException();
                }
                if (engine.getHandshakeStatus() != HandshakeStatus.NOT_HANDSHAKING) {
                    drive();
                }
            }
            int n = Math.min(length, appIn.remaining());
            appIn.get(to, offset, n);
            offset += n;
            length -= n;
        }
    }

    void write(byte[] from, int offset, int length) throws IOException {
        wrap(ByteBuffer.wrap(from, offset, length));
    }

    void close() {
        try {
            engine.closeOutbound();
            synchronized (writing) {
                netOut.clear();
                engine.wrap(NOTHING, netOut);
                out.write(netOut.array(), 0, netOut.position());
                out.flush();
            }
        } catch (IOException | RuntimeException ignored) {
            // The other side is gone already.
        }
        try {
            in.close();
        } catch (IOException ignored) {
        }
        try {
            out.close();
        } catch (IOException ignored) {
        }
    }
}
