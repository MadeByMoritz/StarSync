// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaFormat;
import android.os.Bundle;
import android.view.Surface;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;

import org.json.JSONException;
import org.json.JSONObject;

/**
 * Encodes what the display shows as H.264 and sends it. A turn of the
 * phone ends the encoder and starts one with the new shape.
 */
final class Video implements Runnable {
    private final Wire wire;
    private final Screen screen = new Screen();
    private final int maxSide;
    private final int bitRate;
    private final int frameRate;
    private volatile boolean running = true;
    private volatile MediaCodec codec;
    /** Size of the picture that is sent; the input is given in it. */
    volatile int width;
    volatile int height;
    volatile int deviceWidth;
    volatile int deviceHeight;

    Video(Wire wire, int maxSide, int bitRate, int frameRate) {
        this.wire = wire;
        this.maxSide = maxSide;
        this.bitRate = bitRate;
        this.frameRate = frameRate;
    }

    void stop() {
        running = false;
    }

    /** Asks the encoder for a picture that needs no earlier one. */
    void keyFrame() {
        MediaCodec c = codec;
        if (c != null) {
            Bundle b = new Bundle();
            b.putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0);
            try {
                c.setParameters(b);
            } catch (IllegalStateException ignored) {
            }
        }
    }

    /** The largest size with the shape of the display that fits. */
    private void fit() {
        int w = screen.width;
        int h = screen.height;
        int longer = Math.max(w, h);
        if (maxSide > 0 && longer > maxSide) {
            w = w * maxSide / longer;
            h = h * maxSide / longer;
        }
        // Encoders want even sizes; many want multiples of eight.
        width = Math.max(16, w & ~7);
        height = Math.max(16, h & ~7);
        deviceWidth = screen.width;
        deviceHeight = screen.height;
    }

    @Override
    public void run() {
        try {
            while (running) {
                screen.measure();
                fit();
                round();
            }
        } catch (IOException e) {
            // The computer is gone.
        } catch (ReflectiveOperationException | RuntimeException e) {
            System.err.println("starsync-mirror: video: " + e + (e.getCause() == null ? "" : " / " + e.getCause()));
        } finally {
            screen.release();
            running = false;
        }
    }

    /** One encoder, from its start until the display changes its shape. */
    private void round() throws IOException, ReflectiveOperationException {
        MediaFormat format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height);
        format.setInteger(MediaFormat.KEY_BIT_RATE, bitRate);
        format.setInteger(MediaFormat.KEY_FRAME_RATE, frameRate);
        format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface);
        format.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 10);
        // A still screen produces nothing; the last picture is sent again
        // after a tenth of a second so the computer has it sharp.
        format.setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 100_000);
        MediaCodec c = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC);
        Surface surface = null;
        try {
            c.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
            surface = c.createInputSurface();
            screen.copyInto(surface, width, height);
            c.start();
            codec = c;
            try {
                JSONObject info = new JSONObject()
                        .put("width", width).put("height", height)
                        .put("device_width", deviceWidth).put("device_height", deviceHeight)
                        .put("rotation", screen.rotation)
                        .put("name", android.os.Build.MODEL);
                wire.send(Wire.INFO, info.toString().getBytes(StandardCharsets.UTF_8), null);
            } catch (JSONException e) {
                throw new IOException(e);
            }
            MediaCodec.BufferInfo b = new MediaCodec.BufferInfo();
            long looked = System.nanoTime();
            int w0 = screen.width;
            int h0 = screen.height;
            int r0 = screen.rotation;
            while (running) {
                int i = c.dequeueOutputBuffer(b, 200_000);
                if (i >= 0) {
                    ByteBuffer data = c.getOutputBuffer(i);
                    if (data != null && b.size > 0) {
                        data.position(b.offset);
                        data.limit(b.offset + b.size);
                        int flags = ((b.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0 ? 1 : 0)
                                | ((b.flags & MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0 ? 2 : 0);
                        byte[] head = new byte[9];
                        ByteBuffer.wrap(head).putLong(b.presentationTimeUs).put((byte) flags);
                        wire.send(Wire.VIDEO, head, data);
                    }
                    c.releaseOutputBuffer(i, false);
                    if ((b.flags & MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) {
                        return;
                    }
                }
                long now = System.nanoTime();
                if (now - looked > 300_000_000L) {
                    looked = now;
                    screen.measure();
                    if (screen.width != w0 || screen.height != h0 || screen.rotation != r0) {
                        return;
                    }
                }
            }
        } finally {
            codec = null;
            screen.release();
            try {
                c.stop();
            } catch (IllegalStateException ignored) {
            }
            c.release();
            if (surface != null) {
                surface.release();
            }
        }
    }
}
