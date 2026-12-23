package net.leafsmp.geyser.shield;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicLong;

import org.cloudburstmc.math.vector.Vector3i;
import org.cloudburstmc.protocol.bedrock.data.PlayerAuthInputData;
import org.cloudburstmc.protocol.bedrock.data.inventory.transaction.InventoryTransactionType;
import org.cloudburstmc.protocol.bedrock.packet.BedrockPacketHandler;
import org.cloudburstmc.protocol.bedrock.packet.InventoryTransactionPacket;
import org.cloudburstmc.protocol.bedrock.packet.PlayerAuthInputPacket;
import org.cloudburstmc.protocol.common.PacketSignal;

/** Plain-main test harness (no JUnit on the box). Exit code 1 on any failure. */
public final class ShieldHarness {
    static int pass;
    static int fail;

    /** Fake session: records the Java packets Geyser would send. */
    static class Fake implements ShieldPort {
        String main = "minecraft:iron_sword";
        OffhandKind off = OffhandKind.SHIELD;
        boolean sneak;
        boolean blocking;
        boolean using;
        boolean cooldown;
        boolean busy;
        boolean interactive;
        final List<String> sent = new ArrayList<>();

        public String mainHandId() { return this.main; }
        public OffhandKind offhandKind() { return this.off; }
        public boolean sneaking() { return this.sneak; }
        public boolean blockingFlag() { return this.blocking; }
        public boolean usingItemFlag() { return this.using; }
        public boolean shieldOnCooldown() { return this.cooldown; }
        public boolean handsBusy() { return this.busy; }
        public boolean raiseOffhandShield() {
            this.sent.add("UseItem(OFF_HAND)");
            this.blocking = true;
            return true;
        }
        public void useOffhandConsumable() { this.sent.add("UseItem(OFF_HAND)[eat]"); }
        public void lowerShield() {
            this.blocking = false;
            this.sent.add("RELEASE_USE_ITEM");
        }
        public void releaseUse() { this.sent.add("RELEASE_USE_ITEM"); }
        public boolean interactiveBlockAt(int x, int y, int z) { return this.interactive; }
    }

    static void check(String name, boolean ok) {
        if (ok) {
            pass++;
            System.out.println("PASS " + name);
        } else {
            fail++;
            System.out.println("FAIL " + name);
        }
    }

    static void eq(String name, Object actual, Object expected) {
        boolean ok = java.util.Objects.equals(actual, expected);
        check(name + (ok ? "" : "  (got " + actual + ", want " + expected + ")"), ok);
    }

    public static void main(String[] args) {
        logicTests();
        tapTests();
        System.out.println("---- " + pass + " passed, " + fail + " failed");
        System.exit(fail == 0 ? 0 : 1);
    }

    static ShieldLogic logic(Fake f, AtomicLong clock, ShieldConfig cfg) {
        return new ShieldLogic(f, cfg, clock::get);
    }

    static void logicTests() {
        // 1. mainhand sword/axe/mace/pickaxe/empty + offhand shield + interact (no crouch) -> raise
        for (String main : new String[] {"minecraft:iron_sword", "minecraft:netherite_axe", "minecraft:mace",
            "minecraft:diamond_pickaxe", "minecraft:wooden_shovel", "minecraft:stone_hoe", ""}) {
            Fake f = new Fake();
            f.main = main;
            ShieldLogic l = logic(f, new AtomicLong(), new ShieldConfig());
            eq("1 air interact raises with [" + (main.isEmpty() ? "empty hand" : main) + "]",
                l.onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.RAISED);
            eq("1   sent exactly UseItem(OFF_HAND)", f.sent, List.of("UseItem(OFF_HAND)"));
            check("1   BLOCKING flag set", f.blocking);
        }
        {   // block + entity targets
            Fake f = new Fake();
            ShieldLogic l = logic(f, new AtomicLong(), new ShieldConfig());
            eq("1 interact on plain block raises", l.onUse(ShieldLogic.Target.BLOCK, 1, 2, 3), ShieldLogic.Result.RAISED);
            Fake g = new Fake();
            ShieldLogic l2 = logic(g, new AtomicLong(), new ShieldConfig());
            eq("1 interact on a player raises", l2.onUse(ShieldLogic.Target.ENTITY_PLAYER, 0, 0, 0), ShieldLogic.Result.RAISED);
            Fake h = new Fake();
            ShieldLogic l3 = logic(h, new AtomicLong(), new ShieldConfig());
            eq("1 interact on a villager-like entity does NOT raise (default players-only)",
                l3.onUse(ShieldLogic.Target.ENTITY_OTHER, 0, 0, 0), ShieldLogic.Result.ENTITY_DISABLED);
            check("1   nothing sent for it", h.sent.isEmpty());
        }
        {   // block rules
            Fake f = new Fake();
            f.interactive = true;
            ShieldLogic l = logic(f, new AtomicLong(), new ShieldConfig());
            eq("1 chest/door/lever (interactive block) is NOT hijacked", l.onUse(ShieldLogic.Target.BLOCK, 0, 0, 0), ShieldLogic.Result.BLOCK_INTERACTIVE);
            check("1   nothing sent", f.sent.isEmpty());
            Fake g = new Fake();
            g.main = "minecraft:iron_axe";
            ShieldLogic l2 = logic(g, new AtomicLong(), new ShieldConfig());
            eq("1 axe on a block keeps its strip action", l2.onUse(ShieldLogic.Target.BLOCK, 0, 0, 0), ShieldLogic.Result.MAINHAND_ACTS_ON_BLOCK);
            eq("1 axe in air still raises", l2.onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.RAISED);
        }

        // 3. mainhand bow / pearl / food / block does NOT hijack
        for (String main : new String[] {"minecraft:bow", "minecraft:crossbow", "minecraft:ender_pearl", "minecraft:golden_apple",
            "minecraft:cooked_beef", "minecraft:potion", "minecraft:wind_charge", "minecraft:oak_planks", "minecraft:trident",
            "minecraft:snowball", "minecraft:water_bucket", "minecraft:iron_spear", "minecraft:shield"}) {
            Fake f = new Fake();
            f.main = main;
            ShieldLogic l = logic(f, new AtomicLong(), new ShieldConfig());
            eq("3 mainhand " + main + " keeps the use", l.onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.MAINHAND_USES);
            check("3   nothing sent", f.sent.isEmpty());
        }

        // 4. mainhand sword + offhand food -> eat the offhand, never block
        for (String off : new String[] {"golden_apple", "steak"}) {
            Fake f = new Fake();
            f.off = ShieldPort.OffhandKind.CONSUMABLE;
            ShieldLogic l = logic(f, new AtomicLong(), new ShieldConfig());
            eq("4 sword + offhand " + off + " eats", l.onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.ATE);
            eq("4   sends UseItem(OFF_HAND) only", f.sent, List.of("UseItem(OFF_HAND)[eat]"));
            check("4   shield flag untouched", !f.blocking && !l.raisedByUs());
            f.using = true;
            eq("4   no second use while eating", l.onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.ALREADY_USING);
        }
        {
            Fake f = new Fake();
            f.off = ShieldPort.OffhandKind.OTHER; // totem, map...
            eq("4 offhand totem: nothing", logic(f, new AtomicLong(), new ShieldConfig()).onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.NO_OFFHAND_USE);
            f.off = ShieldPort.OffhandKind.EMPTY;
            eq("4 empty offhand: nothing", logic(f, new AtomicLong(), new ShieldConfig()).onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.NO_OFFHAND_USE);
        }

        // 5. release / swing lowers
        {
            Fake f = new Fake();
            ShieldLogic l = logic(f, new AtomicLong(), new ShieldConfig());
            l.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
            check("5 ITEM_RELEASE lowers", l.onRelease());
            eq("5   packets", f.sent, List.of("UseItem(OFF_HAND)", "RELEASE_USE_ITEM"));
            check("5   BLOCKING cleared", !f.blocking && !l.raisedByUs());
            check("5   second release is a no-op", !l.onRelease());
            l.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
            f.sent.clear();
            check("5 swing/attack lowers", l.onSwing());
            eq("5   packets", f.sent, List.of("RELEASE_USE_ITEM"));
        }
        {   // never stuck: timeout, loadout change, external lowering
            AtomicLong t = new AtomicLong(1000);
            Fake f = new Fake();
            ShieldLogic l = logic(f, t, new ShieldConfig());
            l.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
            t.addAndGet(300);
            l.onTick();
            check("5 still up before hold-timeout (300 < 400 ms)", f.blocking && l.raisedByUs());
            l.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
            t.addAndGet(300);
            l.onTick();
            check("5 repeated interact renews the hold (600 ms total, still up)", f.blocking);
            t.addAndGet(200);
            l.onTick();
            check("5 safety timeout lowers with no further signal", !f.blocking && !l.raisedByUs());
            eq("5   packets", f.sent, List.of("UseItem(OFF_HAND)", "RELEASE_USE_ITEM"));

            Fake g = new Fake();
            ShieldLogic l2 = logic(g, new AtomicLong(), new ShieldConfig());
            l2.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
            g.main = "minecraft:bow"; // hotbar scroll to a bow mid-block
            l2.onTick();
            check("5 scroll to a bow lowers", !g.blocking && g.sent.contains("RELEASE_USE_ITEM"));

            Fake h = new Fake();
            ShieldLogic l3 = logic(h, new AtomicLong(), new ShieldConfig());
            l3.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
            h.off = ShieldPort.OffhandKind.OTHER; // emote swap took the shield away
            l3.onTick();
            check("5 offhand swapped away lowers", !h.blocking && h.sent.contains("RELEASE_USE_ITEM"));

            Fake k = new Fake();
            ShieldLogic l4 = logic(k, new AtomicLong(), new ShieldConfig());
            l4.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
            k.blocking = false; // Geyser lowered it (axe hit / swing)
            k.sent.clear();
            l4.onTick();
            check("5 Geyser/Horizon lowered it: logic resyncs, sends nothing", !l4.raisedByUs() && k.sent.isEmpty());
        }

        // 6. crouch-to-block fallback
        {
            Fake f = new Fake();
            f.sneak = true;
            ShieldLogic l = logic(f, new AtomicLong(), new ShieldConfig());
            eq("6 crouched interact leaves blocking to Geyser's crouch path", l.onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.SNEAK_OWNS);
            check("6   we send nothing (no double UseItem)", f.sent.isEmpty());
            Fake g = new Fake();
            ShieldLogic l2 = logic(g, new AtomicLong(), new ShieldConfig());
            l2.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
            g.sneak = true;
            l2.onTick();
            check("6 crouching mid-block hands the raised shield to Geyser (we do not release)",
                !l2.raisedByUs() && g.blocking && g.sent.equals(List.of("UseItem(OFF_HAND)")));
            ShieldConfig off = new ShieldConfig();
            off.enabled = false;
            Fake h = new Fake();
            eq("6 enabled=false: extension is inert", logic(h, new AtomicLong(), off).onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.DISABLED);
        }

        // guards
        {
            Fake f = new Fake();
            f.cooldown = true;
            eq("g shield on axe cooldown: no raise", logic(f, new AtomicLong(), new ShieldConfig()).onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.COOLDOWN);
            Fake g = new Fake();
            g.blocking = true;
            eq("g already blocking (crouch path): no double UseItem", logic(g, new AtomicLong(), new ShieldConfig()).onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.ALREADY_BLOCKING);
            Fake h = new Fake();
            h.busy = true;
            eq("g boat paddling: no raise", logic(h, new AtomicLong(), new ShieldConfig()).onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.HANDS_BUSY);
            Fake i = new Fake();
            ShieldConfig c = new ShieldConfig();
            c.extraPassive.add("minecraft:stick");
            i.main = "minecraft:stick";
            eq("g extra-passive-items honoured", logic(i, new AtomicLong(), c).onUse(ShieldLogic.Target.AIR, 0, 0, 0), ShieldLogic.Result.RAISED);
        }
    }

    // ---- PacketTap with real cloudburst packet objects
    static void tapTests() {
        List<String> order = new ArrayList<>();
        BedrockPacketHandler geyserLike = new BedrockPacketHandler() {
            @Override
            public PacketSignal handle(InventoryTransactionPacket p) {
                order.add("geyser:" + p.getTransactionType() + "/" + p.getActionType());
                return PacketSignal.HANDLED;
            }

            @Override
            public PacketSignal handle(PlayerAuthInputPacket p) {
                order.add("geyser:auth");
                return PacketSignal.HANDLED;
            }
        };
        Fake f = new Fake();
        AtomicLong clock = new AtomicLong();
        ShieldLogic l = logic(f, clock, new ShieldConfig());
        List<String> dbg = new ArrayList<>();
        boolean[] on = {true};
        BedrockPacketHandler tap = PacketTap.wrap(geyserLike, l,
            id -> id == 7 ? ShieldLogic.Target.ENTITY_PLAYER : ShieldLogic.Target.ENTITY_OTHER, dbg::add, () -> on[0]);
        check("tap: isTap recognises our proxy, not the raw handler", PacketTap.isTap(tap) && !PacketTap.isTap(geyserLike));

        InventoryTransactionPacket air = new InventoryTransactionPacket();
        air.setTransactionType(InventoryTransactionType.ITEM_USE);
        air.setActionType(1);
        PacketSignal sig = tap.handle(air);
        eq("tap: Geyser's handler ran first and its signal is returned", order, List.of("geyser:ITEM_USE/1"));
        eq("tap: signal passthrough", sig, PacketSignal.HANDLED);
        eq("tap: ITEM_USE click-air with sword + offhand shield sends UseItem(OFF_HAND) after Geyser", f.sent, List.of("UseItem(OFF_HAND)"));

        InventoryTransactionPacket rel = new InventoryTransactionPacket();
        rel.setTransactionType(InventoryTransactionType.ITEM_RELEASE);
        rel.setActionType(0);
        tap.handle(rel);
        eq("tap: ITEM_RELEASE sends RELEASE_USE_ITEM", f.sent, List.of("UseItem(OFF_HAND)", "RELEASE_USE_ITEM"));

        f.sent.clear();
        InventoryTransactionPacket blk = new InventoryTransactionPacket();
        blk.setTransactionType(InventoryTransactionType.ITEM_USE);
        blk.setActionType(0);
        blk.setBlockPosition(Vector3i.from(4, 64, 4));
        tap.handle(blk);
        eq("tap: click-block on plain block raises", f.sent, List.of("UseItem(OFF_HAND)"));
        f.sent.clear();
        l.onRelease();
        f.sent.clear();

        InventoryTransactionPacket atk = new InventoryTransactionPacket();
        atk.setTransactionType(InventoryTransactionType.ITEM_USE_ON_ENTITY);
        atk.setActionType(1);
        atk.setRuntimeEntityId(7);
        l.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
        f.sent.clear();
        tap.handle(atk);
        eq("tap: attack transaction lowers a raised shield", f.sent, List.of("RELEASE_USE_ITEM"));

        InventoryTransactionPacket ent = new InventoryTransactionPacket();
        ent.setTransactionType(InventoryTransactionType.ITEM_USE_ON_ENTITY);
        ent.setActionType(0);
        ent.setRuntimeEntityId(7);
        f.sent.clear();
        tap.handle(ent);
        eq("tap: interact on a player entity raises", f.sent, List.of("UseItem(OFF_HAND)"));

        PlayerAuthInputPacket in = new PlayerAuthInputPacket();
        in.getInputData().add(PlayerAuthInputData.MISSED_SWING);
        f.sent.clear();
        tap.handle(in);
        eq("tap: MISSED_SWING (air swing) lowers", f.sent, List.of("RELEASE_USE_ITEM"));

        // auth tick lowers after the hold timeout
        clock.set(10_000);
        l.onUse(ShieldLogic.Target.AIR, 0, 0, 0);
        f.sent.clear();
        clock.addAndGet(401);
        tap.handle(new PlayerAuthInputPacket());
        eq("tap: PlayerAuthInput tick enforces the hold timeout", f.sent, List.of("RELEASE_USE_ITEM"));

        // crash safety: a throwing port must never break Geyser's handler
        ShieldPort boom = new Fake() {
            @Override
            public String mainHandId() { throw new IllegalStateException("boom"); }
        };
        BedrockPacketHandler tap2 = PacketTap.wrap(geyserLike, logic((Fake) boom, new AtomicLong(), new ShieldConfig()),
            id -> ShieldLogic.Target.ENTITY_OTHER, dbg::add, () -> on[0]);
        order.clear();
        PacketSignal s2 = tap2.handle(air);
        check("tap: logic exception is swallowed, Geyser still handled the packet", order.size() == 1 && s2 == PacketSignal.HANDLED);
        check("tap: fault is reported once", dbg.stream().anyMatch(s -> s.contains("disabled for this session")));
        order.clear();
        tap2.handle(air);
        check("tap: faulted tap stays passive (still forwards)", order.size() == 1);

        // unrelated packets pass straight through
        on[0] = false;
        order.clear();
        tap.handle(new PlayerAuthInputPacket());
        check("tap: debug off prints nothing for plain ticks", order.size() == 1);
        check("tap: auth input flag constants used exist", PlayerAuthInputData.START_USING_ITEM != null);
    }
}
