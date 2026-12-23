// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync.mirror;

import android.media.AudioManager;
import android.media.ToneGenerator;

/**
 * Plays a tone as music for a few seconds, to check that the sound of the
 * phone reaches the computer while it is mirrored:
 *
 *   CLASSPATH=/data/local/tmp/starsync.apk app_process / de.madebymoritz.starsync.mirror.Tone [SECONDS]
 */
public final class Tone {
    private Tone() {
    }

    public static void main(String[] args) throws InterruptedException {
        int seconds = args.length > 0 ? Integer.parseInt(args[0]) : 3;
        ToneGenerator g = new ToneGenerator(AudioManager.STREAM_MUSIC, ToneGenerator.MAX_VOLUME);
        g.startTone(ToneGenerator.TONE_DTMF_5, seconds * 1000);
        Thread.sleep(seconds * 1000L + 300);
        g.release();
    }
}
