use anyhow::Result;
use serde_json::json;

use crate::{models::FavoriteKind, service::LinearService};

use super::{
    args_extra::{FavoriteTargetArgs, FavoritesAction},
    format::{print_json, OutputOptions},
};

pub(super) async fn handle_favorites(
    svc: &LinearService,
    action: Option<FavoritesAction>,
    out: OutputOptions,
) -> Result<()> {
    match action.unwrap_or(FavoritesAction::List) {
        FavoritesAction::List => {
            let items = svc.list_favorites().await?;
            if out.json {
                return print_json(&json!({"ok": true, "count": items.len(), "favorites": items}));
            }
            for item in items {
                println!("{}  {}", item.id, item.label);
            }
        }
        FavoritesAction::Add(args) => {
            let FavoriteTargetArgs {
                issue,
                project,
                view,
                document,
            } = args;
            let (kind, target) = [
                (FavoriteKind::Issue, issue),
                (FavoriteKind::Project, project),
                (FavoriteKind::View, view),
                (FavoriteKind::Document, document),
            ]
            .into_iter()
            .find_map(|(kind, target)| target.map(|name| (kind, name)))
            .expect("clap requires a favorite target");
            let favorite = svc.add_favorite(kind, &target).await?;
            if out.json {
                return print_json(&json!({"ok": true, "favorite": favorite}));
            }
            println!("Added {} ({})", favorite.label, favorite.id);
        }
        FavoritesAction::Remove { id } => {
            svc.remove_favorite(&id).await?;
            if out.json {
                return print_json(&json!({"ok": true, "id": id}));
            }
            println!("Removed {id}");
        }
    }
    Ok(())
}
