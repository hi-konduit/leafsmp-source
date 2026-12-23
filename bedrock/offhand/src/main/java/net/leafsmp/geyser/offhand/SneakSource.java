package net.leafsmp.geyser.offhand;

/** What {@link SneakWatcher} needs from a Bedrock session. Faked in tests. */
interface SneakSource {
    boolean sneaking();

    boolean closed();

    boolean onGround();

    /** Send the real Java swap-hands action. */
    void swap();

    /** Run {@code task} once, {@code delayMs} from now, on the session's own thread. */
    void schedule(Runnable task, long delayMs);
}
