package net.leafsmp.geyser.shield;

/**
 * Everything {@link ShieldLogic} needs from one Bedrock session. The Geyser
 * adapter is {@link GeyserShieldPort}; the unit tests use a fake.
 *
 * <p>All methods run on the session's network thread.
 */
public interface ShieldPort {
    /** What the offhand holds, as far as use-by-interact goes. */
    enum OffhandKind { EMPTY, SHIELD, CONSUMABLE, OTHER }

    /** Java item id of the main hand, for example {@code minecraft:iron_sword}. Empty string for an empty hand. */
    String mainHandId();

    OffhandKind offhandKind();

    /** Geyser's own sneak state. While true, Geyser's crouch-to-block path owns blocking. */
    boolean sneaking();

    /** Bedrock {@code BLOCKING} entity flag (the raised-shield animation). */
    boolean blockingFlag();

    /** Bedrock {@code USING_ITEM} entity flag (eating, drawing a bow). */
    boolean usingItemFlag();

    /** The offhand shield is on its post-axe cooldown. */
    boolean shieldOnCooldown();

    /** A boat paddle or container screen owns the hands. */
    boolean handsBusy();

    /**
     * Sends Java {@code ServerboundUseItemPacket(OFF_HAND)} and sets the Bedrock
     * {@code BLOCKING} flag. Same effect as Geyser's own crouch path for an
     * offhand shield. Returns false if nothing was sent.
     */
    boolean raiseOffhandShield();

    /** Sends {@code ServerboundUseItemPacket(OFF_HAND)} for an offhand consumable. */
    void useOffhandConsumable();

    /** Clears {@code BLOCKING}, sends {@code RELEASE_USE_ITEM}, refreshes metadata. */
    void lowerShield();

    /** Sends {@code RELEASE_USE_ITEM} only (used to stop an offhand meal). */
    void releaseUse();

    /** Whether the block at the position opens a screen or toggles when used (Geyser's INTERACTIVE registry). */
    boolean interactiveBlockAt(int x, int y, int z);
}
