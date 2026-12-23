// SPDX-License-Identifier: LicenseRef-MOL-1.0
package de.madebymoritz.starsync;

import android.content.Context;
import android.content.SharedPreferences;
import android.os.Build;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import java.math.BigInteger;
import java.net.Socket;
import java.security.GeneralSecurityException;
import java.security.KeyPairGenerator;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.security.Principal;
import java.security.PrivateKey;
import java.security.cert.Certificate;
import java.security.cert.X509Certificate;
import java.security.spec.ECGenParameterSpec;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;
import java.util.Map;
import java.util.UUID;

import javax.net.ssl.KeyManager;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLEngine;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509ExtendedKeyManager;
import javax.net.ssl.X509ExtendedTrustManager;
import javax.security.auth.x500.X500Principal;

/**
 * Who this phone is and which computers it trusts. The private key never
 * leaves the key store of Android; a computer is known by the fingerprint
 * (SHA-256) of the certificate it shows.
 */
final class Identity {
    private static final String ALIAS = "starsync-device";
    private static final String PREFS = "identity";
    private static final String PAIRED = "paired";

    private final Context context;

    Identity(Context context) {
        this.context = context.getApplicationContext();
    }

    /** A random name of this installation, not tied to the hardware. */
    String id() {
        SharedPreferences p = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String id = p.getString("id", null);
        if (id == null) {
            id = UUID.randomUUID().toString();
            p.edit().putString("id", id).apply();
        }
        return id;
    }

    String name() {
        String maker = Build.MANUFACTURER == null ? "" : Build.MANUFACTURER.trim();
        String model = Build.MODEL == null ? "Android" : Build.MODEL.trim();
        if (maker.isEmpty() || maker.equalsIgnoreCase("unknown") || model.toLowerCase(java.util.Locale.ROOT).startsWith(maker.toLowerCase(java.util.Locale.ROOT))) {
            return model;
        }
        return maker + " " + model;
    }

    private KeyStore store() throws GeneralSecurityException, java.io.IOException {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        if (!ks.containsAlias(ALIAS)) {
            KeyPairGenerator g = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, "AndroidKeyStore");
            long now = System.currentTimeMillis();
            g.initialize(new KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN | KeyProperties.PURPOSE_VERIFY)
                    .setAlgorithmParameterSpec(new ECGenParameterSpec("secp256r1"))
                    // TLS hands the key a finished digest to sign, hence NONE.
                    .setDigests(KeyProperties.DIGEST_NONE, KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_SHA384, KeyProperties.DIGEST_SHA512)
                    .setCertificateSubject(new X500Principal("CN=StarSync"))
                    .setCertificateSerialNumber(BigInteger.ONE)
                    .setCertificateNotBefore(new Date(now - 86400000L))
                    .setCertificateNotAfter(new Date(now + 50L * 365 * 86400000L))
                    .build());
            g.generateKeyPair();
        }
        return ks;
    }

    /** Fingerprint of the own certificate, in hexadecimal. */
    String fingerprint() throws GeneralSecurityException, java.io.IOException {
        return fingerprint(store().getCertificate(ALIAS));
    }

    static String fingerprint(Certificate c) throws GeneralSecurityException {
        byte[] d = MessageDigest.getInstance("SHA-256").digest(c.getEncoded());
        StringBuilder s = new StringBuilder();
        for (byte b : d) {
            s.append(Character.forDigit((b >> 4) & 15, 16)).append(Character.forDigit(b & 15, 16));
        }
        return s.toString();
    }

    /**
     * The six digits both sides show while pairing. They come from both
     * fingerprints, so someone in the middle would change them.
     */
    static String code(String a, String b) throws GeneralSecurityException {
        String first = a.compareTo(b) <= 0 ? a : b;
        String second = a.compareTo(b) <= 0 ? b : a;
        byte[] d = MessageDigest.getInstance("SHA-256").digest((first + second).getBytes(java.nio.charset.StandardCharsets.US_ASCII));
        long n = 0;
        for (int i = 0; i < 8; i++) {
            n = (n << 8) | (d[i] & 0xff);
        }
        return String.format(java.util.Locale.ROOT, "%06d", Long.remainderUnsigned(n, 1000000L));
    }

    /** An engine for the side that is waited on: the phone. */
    SSLEngine engine() throws GeneralSecurityException, java.io.IOException {
        final KeyStore ks = store();
        KeyManager keys = new X509ExtendedKeyManager() {
            @Override public String chooseEngineServerAlias(String type, Principal[] issuers, SSLEngine e) { return ALIAS; }
            @Override public String chooseServerAlias(String type, Principal[] issuers, Socket s) { return ALIAS; }
            @Override public String chooseClientAlias(String[] types, Principal[] issuers, Socket s) { return ALIAS; }
            @Override public String[] getServerAliases(String type, Principal[] issuers) { return new String[] {ALIAS}; }
            @Override public String[] getClientAliases(String type, Principal[] issuers) { return new String[] {ALIAS}; }
            @Override public X509Certificate[] getCertificateChain(String alias) {
                try {
                    return new X509Certificate[] {(X509Certificate) ks.getCertificate(ALIAS)};
                } catch (GeneralSecurityException e) {
                    return null;
                }
            }
            @Override public PrivateKey getPrivateKey(String alias) {
                try {
                    return (PrivateKey) ks.getKey(ALIAS, null);
                } catch (GeneralSecurityException e) {
                    return null;
                }
            }
        };
        // Every certificate passes the handshake, which still proves that
        // the other side holds its key. Whether it is trusted is decided
        // afterwards, by its fingerprint.
        TrustManager anyone = new X509ExtendedTrustManager() {
            @Override public void checkClientTrusted(X509Certificate[] c, String a, Socket s) { }
            @Override public void checkServerTrusted(X509Certificate[] c, String a, Socket s) { }
            @Override public void checkClientTrusted(X509Certificate[] c, String a, SSLEngine e) { }
            @Override public void checkServerTrusted(X509Certificate[] c, String a, SSLEngine e) { }
            @Override public void checkClientTrusted(X509Certificate[] c, String a) { }
            @Override public void checkServerTrusted(X509Certificate[] c, String a) { }
            @Override public X509Certificate[] getAcceptedIssuers() { return new X509Certificate[0]; }
        };
        SSLContext ctx = SSLContext.getInstance("TLSv1.3");
        ctx.init(new KeyManager[] {keys}, new TrustManager[] {anyone}, null);
        SSLEngine engine = ctx.createSSLEngine();
        engine.setUseClientMode(false);
        engine.setNeedClientAuth(true);
        engine.setEnabledProtocols(new String[] {"TLSv1.3"});
        return engine;
    }

    // --- the computers this phone trusts ---

    private SharedPreferences paired() {
        return context.getSharedPreferences(PAIRED, Context.MODE_PRIVATE);
    }

    boolean isPaired(String fingerprint) {
        return paired().contains(fingerprint);
    }

    void pair(String fingerprint, String name) {
        paired().edit().putString(fingerprint, name).apply();
    }

    void unpair(String fingerprint) {
        paired().edit().remove(fingerprint).apply();
    }

    /** Fingerprint and name of every trusted computer. */
    List<String[]> all() {
        List<String[]> list = new ArrayList<>();
        for (Map.Entry<String, ?> e : paired().getAll().entrySet()) {
            list.add(new String[] {e.getKey(), String.valueOf(e.getValue())});
        }
        return list;
    }
}
