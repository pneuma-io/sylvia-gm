//! What spatial queries ask and what scene objects are.

/// What a spatial query asks; its result answers the same kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryKind {
    Ray,
    Exposure,
    Path,
    CrossedZones,
    CrossedTerrain,
    Area,
    BodyProximity,
    CircleOverlap,
    Sweep,
    CircleRoute,
    Placement,
}

impl QueryKind {
    pub const ALL: [Self; 11] = [
        Self::Ray,
        Self::Exposure,
        Self::Path,
        Self::CrossedZones,
        Self::CrossedTerrain,
        Self::Area,
        Self::BodyProximity,
        Self::CircleOverlap,
        Self::Sweep,
        Self::CircleRoute,
        Self::Placement,
    ];

    /// The name a payload's `kind` carries.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ray => "ray",
            Self::Exposure => "exposure",
            Self::Path => "path",
            Self::CrossedZones => "crossed_zones",
            Self::CrossedTerrain => "crossed_terrain",
            Self::Area => "area",
            Self::BodyProximity => "body_proximity",
            Self::CircleOverlap => "circle_overlap",
            Self::Sweep => "sweep",
            Self::CircleRoute => "circle_route",
            Self::Placement => "placement",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

impl serde::Serialize for QueryKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// What a scene object is. The variants are in name order, so kinds sort as their names do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ObjectKind {
    Entity,
    Geometry,
    Zone,
}

impl ObjectKind {
    pub(crate) const ALL: [Self; 3] = [Self::Entity, Self::Geometry, Self::Zone];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Entity => "entity",
            Self::Geometry => "geometry",
            Self::Zone => "zone",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// The scene collection holding this kind, as queries' `include` names it.
    pub(crate) const fn collection(self) -> &'static str {
        match self {
            Self::Entity => "entities",
            Self::Geometry => "geometry",
            Self::Zone => "zones",
        }
    }
}

impl serde::Serialize for ObjectKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::ObjectKind;

    #[test]
    fn object_kinds_sort_as_their_names() {
        let mut kinds = ObjectKind::ALL;
        kinds.sort();
        let mut names = ObjectKind::ALL.map(ObjectKind::as_str);
        names.sort_unstable();
        assert_eq!(kinds.map(ObjectKind::as_str), names);
    }
}
