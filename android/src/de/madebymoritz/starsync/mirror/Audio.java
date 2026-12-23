// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import android.media.AudioFormat;
import android.media.AudioRecord;
import android.media.MediaRecorder;

import java.io.IOException;
import java.nio.ByteBuffer;

/**
 * Sends what the phone plays, as 16 bit stereo at 48 kHz. While this runs
 * the phone itself stays silent: the sound goes to the computer instead.
 * Android allows the shell this from version 11.
 */
final class Audio implements Runnable {
    static final int RATE = 48000;
    private final Wire wire;
    private volatile boolean running = true;

    Audio(Wire wire) {
        this.wire = wire;
    }

    void stop() {
        running = false;
    }

    @Override
    public void run() {
        AudioRecord record = null;
        try {
            AudioFormat format = new AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setSampleRate(RATE)
                    .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
                    .build();
            int size = Math.max(AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_STEREO, AudioFormat.ENCODING_PCM_16BIT), 16 * 1024);
            AudioRecord.Builder b = new AudioRecord.Builder()
                    .setAudioSource(MediaRecorder.AudioSource.REMOTE_SUBMIX)
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(size);
            if (Shell.sdk() >= 31) {
                b.setContext(Shell.context());
            }
            record = b.build();
            record.startRecording();
            ByteBuffer buffer = ByteBuffer.allocateDirect(4800 * 4 / 5);
            long frames = 0;
            while (running) {
                buffer.clear();
                int n = record.read(buffer, buffer.capacity());
                if (n < 0) {
                    throw new IOException("read " + n);
                }
                if (n == 0) {
                    continue;
                }
                buffer.position(0);
                buffer.limit(n);
                byte[] head = new byte[8];
                ByteBuffer.wrap(head).putLong(frames * 1_000_000L / RATE);
                wire.send(Wire.AUDIO, head, buffer);
                frames += n / 4;
            }
        } catch (IOException e) {
            // The computer is gone.
        } catch (ReflectiveOperationException | RuntimeException e) {
            System.err.println("starsync-mirror: audio: " + e);
        } finally {
            if (record != null) {
                try {
                    record.stop();
                } catch (IllegalStateException ignored) {
                }
                record.release();
            }
        }
    }
}
