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
    /** Puts away what {@link #comeForward} put on the screen. */
    private final Runnable back;
    private volatile boolean running = true;

    Audio(Wire wire, Runnable back) {
        this.wire = wire;
        this.back = back;
    }

    /**
     * Android 11 lets nobody record who is not in front. The shell has one
     * window of its own, a question about a memory dump; it is shown for a
     * moment so that recording may start, and put away again.
     */
    private boolean comeForward(AudioRecord record) throws InterruptedException {
        try {
            Runtime.getRuntime().exec(new String[] {"am", "start", "-n", "com.android.shell/.HeapDumpActivity"}).waitFor();
        } catch (IOException e) {
            return false;
        }
        boolean started = false;
        for (int i = 0; i < 12 && !started; i++) {
            Thread.sleep(150);
            record.startRecording();
            started = record.getRecordingState() == AudioRecord.RECORDSTATE_RECORDING;
        }
        // The window needs a moment before "back" can put it away.
        Thread.sleep(700);
        back.run();
        return started;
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
            } else {
                Shell.standInForAnApp();
            }
            record = b.build();
            record.startRecording();
            boolean started = record.getRecordingState() == AudioRecord.RECORDSTATE_RECORDING;
            if (!started && Shell.sdk() == 30) {
                started = comeForward(record);
            }
            if (!started) {
                System.err.println("starsync-mirror: audio: Android does not let the sound be recorded");
                return;
            }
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
        } catch (ReflectiveOperationException | RuntimeException | InterruptedException e) {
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
