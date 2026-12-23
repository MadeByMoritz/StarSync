// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.widget.Toast;

import java.util.ArrayList;
import java.util.List;

/** "Send to the computer" in the share sheet: text, links and files. */
public final class ShareActivity extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        final SyncService service = SyncService.get();
        final Session session = service == null ? null : service.session();
        if (session == null || !session.paired()) {
            Toast.makeText(this, R.string.share_none, Toast.LENGTH_LONG).show();
            finish();
            return;
        }
        Intent i = getIntent();
        final List<Uri> files = new ArrayList<>();
        if (Intent.ACTION_SEND_MULTIPLE.equals(i.getAction())) {
            List<Uri> many = i.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (many != null) {
                files.addAll(many);
            }
        } else {
            Uri one = i.getParcelableExtra(Intent.EXTRA_STREAM);
            if (one != null) {
                files.add(one);
            }
        }
        if (files.isEmpty()) {
            CharSequence text = i.getCharSequenceExtra(Intent.EXTRA_TEXT);
            boolean sent = false;
            if (text != null && text.length() > 0) {
                String t = text.toString().trim();
                if (t.matches("https?://\\S+")) {
                    try {
                        sent = session.send(Session.message("url").put("url", t));
                    } catch (org.json.JSONException ignored) {
                    }
                } else {
                    sent = service.sendText(t);
                }
            }
            Toast.makeText(this, sent ? R.string.sent : R.string.nothing_to_send, Toast.LENGTH_SHORT).show();
            finish();
            return;
        }
        Toast.makeText(this, getResources().getQuantityString(R.plurals.share_sending, files.size(), files.size()), Toast.LENGTH_SHORT).show();
        // The permission to read what was shared lasts as long as this
        // activity, so it stays until everything is through.
        new Thread(() -> {
            int good = 0;
            for (Uri u : files) {
                if (session.sendFile(u)) {
                    good++;
                }
            }
            final int done = good;
            runOnUiThread(() -> {
                Toast.makeText(this, done == files.size() ? getString(R.string.sent) : getString(R.string.share_failed, files.size() - done), Toast.LENGTH_LONG).show();
                finish();
            });
        }, "starsync-share").start();
    }
}
