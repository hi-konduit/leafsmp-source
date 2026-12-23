//! The Temples page of `/leaf`: a how-to-play list of the four POIs and Summer's vault countdown.
use super::*;
use serde_json::Value;

impl Leaf {
    pub(crate) fn tm_page(&self, _p: &Player, body: &mut Vec<String>, _actions: &mut Vec<Value>) {
        let Some(layout) = &self.tm.layout else {
            body.push(format!("Temples are off ({}).", self.tm.error.as_deref().unwrap_or("disabled")));
            return;
        };
        let cfg = &self.tm.cfg;
        body.push("Temples are four always-on fights, one per season. Kill the mobs for the drops. PvP is on inside, building is blocked, and more players inside means more mobs.".to_owned());
        for season in ["spring", "summer", "autumn", "winter"] {
            let Some((id, t)) = layout.of_season(season) else { continue };
            let Some(poi) = cfg.poi_of(id) else { continue };
            body.push(text::poi_line(&t.name, poi, &t.dimension, t.waves.arena_center));
            body.push(format!("Loot: {}", poi.loot));
            body.push(text::live_line(self.tm.pois.get(id).map_or(0, |r| r.players)));
            if poi.restock_hours > 0 {
                body.push(format!("{} (refills every {} h)", self.tm_vault_text(id), poi.restock_hours));
            }
        }
        body.push("Summer lets you place respawn anchors, end crystals, TNT, rails and TNT minecarts to fight; they are cleared after a while.".to_owned());
    }
}
