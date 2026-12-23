package net.leafsmp.geyser.offhand;

/**
 * Pure double-sneak state machine. No Geyser types, so a test can drive it with a fake clock.
 *
 * <p>Only <em>rising</em> edges count (not-sneaking to sneaking). Holding sneak makes no
 * new edge, so a held crouch never swaps. Two rising edges at most {@link #WINDOW_MS} apart
 * swap once. After a swap, every edge inside {@link #COOLDOWN_MS} is swallowed and also
 * clears the pending first tap, so a triple or quad tap can never swap back.
 */
final class DoubleSneakDetector {
    static final long WINDOW_MS = 400;
    static final long COOLDOWN_MS = 500;
    private static final long NONE = Long.MIN_VALUE;

    private boolean previous;
    private long lastRise = NONE;
    private long cooldownUntil = NONE;

    /**
     * Feed one sneak sample.
     *
     * @param sneaking current sneak state
     * @param nowMs    monotonic milliseconds
     * @param allowed  false while a guard (for example in the air) forbids a swap
     * @return true when the caller must swap hands now
     */
    boolean update(boolean sneaking, long nowMs, boolean allowed) {
        boolean rising = sneaking && !previous;
        previous = sneaking;
        if (!rising) {
            return false;
        }
        if (!allowed || (cooldownUntil != NONE && nowMs < cooldownUntil)) {
            lastRise = NONE;
            return false;
        }
        if (lastRise != NONE && nowMs - lastRise <= WINDOW_MS) {
            lastRise = NONE;
            cooldownUntil = nowMs + COOLDOWN_MS;
            return true;
        }
        lastRise = nowMs;
        return false;
    }
}
