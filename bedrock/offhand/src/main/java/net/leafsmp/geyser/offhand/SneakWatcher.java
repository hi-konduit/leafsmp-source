package net.leafsmp.geyser.offhand;

import java.util.concurrent.atomic.AtomicBoolean;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;
import java.util.function.LongSupplier;

/**
 * Samples one session's sneak state every {@link #POLL_MS} ms and swaps on a double sneak.
 * Geyser 2.12.2 has no sneak event, so sampling is the only route from an extension.
 * It runs only while the player has double-sneak on, so an opted-out player costs nothing.
 */
final class SneakWatcher {
    static final long POLL_MS = 10;

    private final SneakSource source;
    private final DoubleSneakDetector detector = new DoubleSneakDetector();
    private final LongSupplier clock;
    private final BooleanSupplier enabled;
    private final boolean airGuard;
    private final Consumer<Throwable> onError;
    private final AtomicBoolean running = new AtomicBoolean();

    SneakWatcher(SneakSource source, LongSupplier clock, BooleanSupplier enabled, boolean airGuard,
                 Consumer<Throwable> onError) {
        this.source = source;
        this.clock = clock;
        this.enabled = enabled;
        this.airGuard = airGuard;
        this.onError = onError;
    }

    /** Start the sampling loop. Does nothing when it already runs. */
    void start() {
        if (running.compareAndSet(false, true)) {
            source.schedule(this::tick, POLL_MS);
        }
    }

    boolean running() {
        return running.get();
    }

    void tick() {
        try {
            if (source.closed() || !enabled.getAsBoolean()) {
                running.set(false);
                return;
            }
            boolean allowed = !airGuard || source.onGround();
            if (detector.update(source.sneaking(), clock.getAsLong(), allowed)) {
                source.swap();
            }
            source.schedule(this::tick, POLL_MS);
        } catch (RuntimeException | LinkageError e) {
            running.set(false);
            onError.accept(e);
        }
    }
}
