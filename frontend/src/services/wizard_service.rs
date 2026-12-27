//! The requests of the filter wizard.

use crate::{
    error::Error,
    services::{get_base_href, request_get, request_post, PlaylistService},
};
use shared::{
    model::{
        WizardConvertDto, WizardConvertRequestDto, WizardCountDto, WizardDeleteDto, WizardGroupDto, WizardOpenDto,
        WizardOpenRequestDto, WizardOverviewDto, WizardPreviewDto, WizardPreviewRequestDto, WizardSaveDto,
        WizardSaveResultDto,
    },
    utils::concat_path_leading_slash,
};

fn path(what: &str) -> String { concat_path_leading_slash(&get_base_href(), &format!("api/v1/wizard{what}")) }

async fn wizard<T, R>(what: &str, body: T) -> Result<R, Error>
where
    T: serde::Serialize + std::fmt::Debug,
    R: serde::de::DeserializeOwned + std::fmt::Debug + 'static,
{
    request_post::<T, R>(&path(what), body, None, None).await?.ok_or(Error::RequestError)
}

impl PlaylistService {
    pub async fn wizard_overview(&self) -> Result<WizardOverviewDto, Error> {
        request_get::<WizardOverviewDto>(&path(""), None, None).await?.ok_or(Error::RequestError)
    }

    pub async fn wizard_counts(&self) -> Result<Vec<WizardCountDto>, Error> {
        request_get::<Vec<WizardCountDto>>(&path("/counts"), None, None).await?.ok_or(Error::RequestError)
    }

    pub async fn wizard_open(&self, request: WizardOpenRequestDto) -> Result<WizardOpenDto, Error> {
        wizard("/open", request).await
    }

    pub async fn wizard_groups(&self, request: WizardOpenRequestDto) -> Result<Vec<WizardGroupDto>, Error> {
        wizard("/groups", request).await
    }

    pub async fn wizard_preview(&self, request: WizardPreviewRequestDto) -> Result<WizardPreviewDto, Error> {
        wizard("/preview", request).await
    }

    pub async fn wizard_convert(&self, request: WizardConvertRequestDto) -> Result<WizardConvertDto, Error> {
        wizard("/convert", request).await
    }

    pub async fn wizard_save(&self, request: WizardSaveDto) -> Result<WizardSaveResultDto, Error> {
        wizard("/save", request).await
    }

    pub async fn wizard_delete(&self, request: WizardDeleteDto) -> Result<WizardOverviewDto, Error> {
        wizard("/delete", request).await
    }
}
