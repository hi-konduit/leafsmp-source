package net.leafsmp.geyser.shield;

import java.util.Set;

/** Decides whether a main-hand item leaves the interact button free for the offhand. */
public final class ItemClass {
    private ItemClass() {
    }

    /**
     * True when the main-hand item has no right-click action in air, so Java would
     * fall through to the offhand. Tools that act on blocks (axe, shovel, hoe) are
     * passive in air only: see {@link #actsOnBlocks(String)}.
     */
    public static boolean passive(String id, Set<String> extra) {
        if (id == null || id.isEmpty()) {
            return true;
        }
        if (extra.contains(id)) {
            return true;
        }
        return id.endsWith("_sword") || id.endsWith("_axe") || id.endsWith("_pickaxe")
            || id.endsWith("_shovel") || id.endsWith("_hoe") || id.equals("minecraft:mace");
    }

    /** Axes strip logs, shovels flatten paths, hoes till: a click on a block may be theirs. */
    public static boolean actsOnBlocks(String id) {
        return id != null && (id.endsWith("_axe") || id.endsWith("_shovel") || id.endsWith("_hoe"));
    }
}
