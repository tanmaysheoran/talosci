use serde::{Deserialize, Deserializer, Serialize};

use crate::error::{Result, TalosError};

/// GPU backend selected for optional acceleration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuBackend {
    #[default]
    Cuda,
    Vulkan,
}

impl GpuBackend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cuda => "cuda",
            Self::Vulkan => "vulkan",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("cuda") {
            Ok(Self::Cuda)
        } else if value.eq_ignore_ascii_case("vulkan") {
            Ok(Self::Vulkan)
        } else {
            Err(TalosError::InvalidOperation(
                "compute.backend must be cuda or vulkan".into(),
            ))
        }
    }
}

impl<'de> Deserialize<'de> for GpuBackend {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ComputeSection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<GpuBackend>,
}

impl ComputeSection {
    pub(super) fn is_empty(&self) -> bool {
        self.gpu.is_none() && self.backend.is_none()
    }
}
