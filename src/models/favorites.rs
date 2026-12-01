use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy)]
pub enum FavoriteKind {
    Issue,
    Project,
    View,
    Document,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Favorite {
    pub id: String,
    pub fav_type: String,
    pub sort_order: f64,
    pub label: String,
    pub issue_id: Option<String>,
    pub project_id: Option<String>,
    pub custom_view_id: Option<String>,
    pub document_id: Option<String>,
    pub cycle_id: Option<String>,
    pub team_id: Option<String>,
    pub url: Option<String>,
}

impl Favorite {
    pub fn target(&self, kind: FavoriteKind) -> Option<&str> {
        match kind {
            FavoriteKind::Issue => self.issue_id.as_deref(),
            FavoriteKind::Project => self.project_id.as_deref(),
            FavoriteKind::View => self.custom_view_id.as_deref(),
            FavoriteKind::Document => self.document_id.as_deref(),
        }
    }

    pub(crate) fn demo(kind: FavoriteKind, target: String, label: String, sort_order: f64) -> Self {
        let mut favorite = Self {
            id: format!("fav-{target}"),
            label,
            sort_order,
            ..Self::default()
        };
        let (name, field) = match kind {
            FavoriteKind::Issue => ("issue", &mut favorite.issue_id),
            FavoriteKind::Project => ("project", &mut favorite.project_id),
            FavoriteKind::View => ("customView", &mut favorite.custom_view_id),
            FavoriteKind::Document => ("document", &mut favorite.document_id),
        };
        favorite.fav_type = name.into();
        *field = Some(target);
        favorite
    }
}
