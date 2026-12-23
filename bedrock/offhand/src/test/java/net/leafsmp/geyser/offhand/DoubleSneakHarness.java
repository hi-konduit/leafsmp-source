package net.leafsmp.geyser.offhand;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.PriorityQueue;

/** Unit tests for double sneak: detector rules, then the watcher against a fake session and clock. */
public final class DoubleSneakHarness {
    private static int failures;
    private static int checks;

    /** Sneak press at the given times (ms), each held 60 ms. Returns the swap count. */
    static int detector(long... pressTimes) {
        DoubleSneakDetector d = new DoubleSneakDetector();
        int swaps = 0;
        long end = pressTimes[pressTimes.length - 1] + 1000;
        for (long t = 0; t <= end; t += 10) {
            boolean down = false;
            for (long p : pressTimes) {
                if (t >= p && t < p + 60) down = true;
            }
            if (d.update(down, t, true)) swaps++;
        }
        return swaps;
    }

    /** Fake session + scheduler: a virtual clock that runs tasks in order. */
    static class Fake implements SneakSource {
        long now;
        boolean sneaking, closed, ground = true;
        int swaps;
        final PriorityQueue<long[]> q = new PriorityQueue<>((a, b) -> Long.compare(a[0], b[0]));
        final List<Runnable> tasks = new ArrayList<>();

        public boolean sneaking() { return sneaking; }
        public boolean closed() { return closed; }
        public boolean onGround() { return ground; }
        public void swap() { swaps++; }
        public void schedule(Runnable task, long delayMs) {
            tasks.add(task);
            q.add(new long[] {now + delayMs, tasks.size() - 1});
        }
        void runUntil(long t) {
            while (!q.isEmpty() && q.peek()[0] <= t) {
                long[] e = q.poll();
                now = e[0];
                tasks.get((int) e[1]).run();
            }
            now = t;
        }
    }

    static int watcher(boolean airGuard, boolean ground, boolean[] enabled, long... presses) {
        Fake f = new Fake();
        f.ground = ground;
        SneakWatcher w = new SneakWatcher(f, () -> f.now, () -> enabled[0], airGuard, e -> { throw new AssertionError(e); });
        w.start();
        long end = presses[presses.length - 1] + 1000;
        for (long t = 0; t <= end; t += 5) {
            f.runUntil(t);
            boolean down = false;
            for (long p : presses) if (t >= p && t < p + 60) down = true;
            f.sneaking = down;
        }
        return f.swaps;
    }

    static void eq(String name, int want, int got) {
        checks++;
        boolean ok = want == got;
        if (!ok) failures++;
        System.out.println((ok ? "PASS " : "FAIL ") + name + " (want " + want + ", got " + got + ")");
    }

    static void is(String name, boolean cond) {
        eq(name, 1, cond ? 1 : 0);
    }

    public static void main(String[] args) throws Exception {
        // Detector (edge-to-edge gaps).
        eq("detector: single sneak -> 0 swaps", 0, detector(1000));
        eq("detector: sneak held 5 s (never released) -> 0 swaps", 0, detectorHold());
        eq("detector: slow double sneak, 460 ms apart -> 0 swaps", 0, detector(1000, 1460));
        eq("detector: slow double sneak, 450 ms apart -> 0 swaps", 0, detector(1000, 1450));
        eq("detector: fast double sneak, 200 ms apart -> 1 swap", 1, detector(1000, 1200));
        eq("detector: fast double sneak, 400 ms apart (edge of window) -> 1 swap", 1, detector(1000, 1400));
        eq("detector: triple sneak 150 ms apart -> 1 swap (no swap back)", 1, detector(1000, 1150, 1300));
        eq("detector: quad sneak 100 ms apart -> 1 swap (no swap back)", 1, detector(1000, 1100, 1200, 1300));
        eq("detector: two separate doubles 2 s apart -> 2 swaps", 2, detector(1000, 1200, 3000, 3200));
        eq("detector: double, then a fast second double inside the cooldown -> 1 swap", 1, detector(1000, 1150, 1300, 1450));
        eq("detector: tap, long gap, tap, fast tap -> 1 swap", 1, detector(1000, 2000, 2200));
        eq("detector: crouch-bridge taps 500 ms apart -> 0 swaps", 0, detector(1000, 1500, 2000, 2500, 3000));

        // Watcher against a fake session (10 ms polling).
        boolean[] on = {true};
        eq("watcher: single sneak -> 0 swaps", 0, watcher(false, true, on, 1000));
        eq("watcher: slow double (460 ms) -> 0 swaps", 0, watcher(false, true, on, 1000, 1460));
        eq("watcher: fast double (300 ms) -> 1 swap", 1, watcher(false, true, on, 1000, 1300));
        eq("watcher: quad sneak -> 1 swap", 1, watcher(false, true, on, 1000, 1100, 1200, 1300));
        eq("watcher: toggle OFF -> 0 swaps", 0, watcher(false, true, new boolean[] {false}, 1000, 1200));
        eq("watcher: air guard on, airborne -> 0 swaps", 0, watcher(true, false, on, 1000, 1200));
        eq("watcher: air guard on, grounded -> 1 swap", 1, watcher(true, true, on, 1000, 1200));
        eq("watcher: air guard off, airborne -> 1 swap", 1, watcher(false, false, on, 1000, 1200));

        // Watcher lifecycle: stops on close and on toggle off, restarts after toggle on.
        Fake f = new Fake();
        boolean[] en = {true};
        SneakWatcher w = new SneakWatcher(f, () -> f.now, () -> en[0], false, e -> { throw new AssertionError(e); });
        w.start();
        w.start();
        f.runUntil(100);
        is("watcher: second start() does not add a second loop", f.q.size() == 1);
        en[0] = false;
        f.runUntil(200);
        is("watcher: toggle OFF stops the loop", !w.running() && f.q.isEmpty());
        en[0] = true;
        w.start();
        is("watcher: toggle ON restarts the loop", w.running() && f.q.size() == 1);
        f.closed = true;
        f.runUntil(400);
        is("watcher: closed session stops the loop", !w.running() && f.q.isEmpty());

        // Errors stop the loop and are reported once, never thrown.
        List<Throwable> errs = new ArrayList<>();
        Fake bad = new Fake() {
            @Override public boolean sneaking() { throw new IllegalStateException("boom"); }
        };
        SneakWatcher bw = new SneakWatcher(bad, () -> bad.now, () -> true, false, errs::add);
        bw.start();
        bad.runUntil(100);
        is("watcher: internal error stops the loop and is reported", !bw.running() && errs.size() == 1);

        // Settings + command parsing.
        Path dir = Files.createTempDirectory("leafoffhand-test");
        Path file = dir.resolve("sub/doublesneak.properties");
        DoubleSneakSettings s = new DoubleSneakSettings(true, file);
        is("settings: default ON", s.enabled("123"));
        s.set("123", false);
        is("settings: override OFF", !s.enabled("123"));
        is("settings: other player keeps default", s.enabled("456"));
        DoubleSneakSettings s2 = new DoubleSneakSettings(true, file);
        s2.load();
        is("settings: override survives a restart", !s2.enabled("123") && s2.enabled("456"));
        is("settings: default OFF respected", !new DoubleSneakSettings(false, null).enabled("x"));
        is("parse: on", Boolean.TRUE.equals(DoubleSneakSettings.parseToggle(new String[] {"on"})));
        is("parse: OFF (case)", Boolean.FALSE.equals(DoubleSneakSettings.parseToggle(new String[] {"OFF"})));
        is("parse: empty args -> status", DoubleSneakSettings.parseToggle(new String[0]) == null);
        is("parse: junk -> status", DoubleSneakSettings.parseToggle(new String[] {"maybe"}) == null);

        // /offhand doublesneak on|off|status through LeafOffhand.runDoubleSneak, on a fake connection.
        java.util.List<String> said = new ArrayList<>();
        int[] swapped = {0};
        org.geysermc.geyser.api.connection.GeyserConnection conn = (org.geysermc.geyser.api.connection.GeyserConnection)
            java.lang.reflect.Proxy.newProxyInstance(DoubleSneakHarness.class.getClassLoader(),
                new Class<?>[] {org.geysermc.geyser.api.connection.GeyserConnection.class}, (pr, m, a) -> {
                    switch (m.getName()) {
                        case "sendMessage": said.add(String.valueOf(a[0])); return null;
                        case "xuid": return "2535000000000001";
                        case "bedrockUsername": return "Tester";
                        case "requestOffhandSwap": swapped[0]++; return null;
                        case "hashCode": return 7;
                        case "equals": return pr == a[0];
                        case "toString": return "fake-connection";
                        default: return null;
                    }
                });
        LeafOffhand ext = new LeafOffhand();
        ext.sneakSupported = true;
        ext.runDoubleSneak(conn, new String[0]);
        ext.runDoubleSneak(conn, new String[] {"off"});
        ext.runDoubleSneak(conn, new String[0]);
        ext.runDoubleSneak(conn, new String[] {"on"});
        is("command: status says ON by default", said.get(0).contains("is ON"));
        is("command: 'off' confirms OFF", said.get(1).contains("now OFF"));
        is("command: status then says OFF", said.get(2).contains("is OFF"));
        is("command: 'on' confirms ON", said.get(3).contains("now ON"));
        is("command: toggling never swaps hands", swapped[0] == 0);
        LeafOffhand unsupported = new LeafOffhand();
        unsupported.sneakSupported = false;
        said.clear();
        unsupported.runDoubleSneak(conn, new String[] {"on"});
        is("command: unavailable internals -> clear message, no crash", said.size() == 1 && said.get(0).contains("unavailable"));

        System.out.println(failures == 0 ? "DOUBLE-SNEAK HARNESS PASS (" + checks + " checks)"
            : "DOUBLE-SNEAK HARNESS FAIL: " + failures + " of " + checks);
        System.exit(failures == 0 ? 0 : 1);
    }

    private static int detectorHold() {
        DoubleSneakDetector d = new DoubleSneakDetector();
        int swaps = 0;
        for (long t = 1000; t < 6000; t += 10) if (d.update(true, t, true)) swaps++;
        return swaps;
    }
}
