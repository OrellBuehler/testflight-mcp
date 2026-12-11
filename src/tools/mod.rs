pub mod analytics;
pub mod apps;
pub mod assets;
pub mod ci;
pub mod diagnostics;
pub mod feedback;
pub mod listing;
pub mod metadata;
pub mod notary;
pub mod pricing;
pub mod provisioning;
pub mod release;
pub mod reviews;
pub mod screenshots;
pub mod shared;
pub mod testers;
pub mod testflight;
pub mod uploads;

use crate::registry::{Ctx, Registry};

pub fn register_all(r: &mut Registry, ctx: &Ctx) {
    feedback::register(r, ctx);
    apps::register(r, ctx);
    testflight::register(r, ctx);
    testers::register(r, ctx);
    analytics::register(r, ctx);
    provisioning::register(r, ctx);
    metadata::register(r, ctx);
    diagnostics::register(r, ctx);
    ci::register(r, ctx);
    screenshots::register(r, ctx);
    assets::register(r, ctx);
    listing::register(r, ctx);
    pricing::register(r, ctx);
    release::register(r, ctx);
    reviews::register(r, ctx);
    uploads::register(r, ctx);
    notary::register(r, ctx);
}
