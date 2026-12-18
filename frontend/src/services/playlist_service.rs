use crate::{
    error::Error,
    services::{get_base_href, request_get, request_post, Encoding},
};
use futures::join;
use indexmap::IndexMap;
use log::error;
use shared::{
    model::{
        EpgChannel, EpgTv, FilterCheckRequestDto, FilterCheckResultDto, FilterMatchGroupDto, FilterMatchesRequestDto, MapperGroupDto, TemplateEditDto, TemplateListDto, MapperSaveDto, MapperStateDto, PlaylistEpgRequest, PlaylistRequest, PlaylistUrlResolveRequest, SeriesStreamProperties,
        UiPlaylistCategories, UiPlaylistGroup, UiPlaylistItem, XtreamCluster, XtreamSeriesInfoDoc,
    },
    utils::concat_path_leading_slash,
};
use std::rc::Rc;

pub struct PlaylistService {
    mapper_api_path: String,
    api_base: String,
    target_update_api_path: String,
    playlist_api_live_path: String,
    playlist_api_vod_path: String,
    playlist_api_series_path: String,
    playlist_api_resolve_url_path: String,
    playlist_api_epg_path: String,
    playlist_api_series_info_path: String,
    playlist_api_episode_info_path: String,
}
impl Default for PlaylistService {
    fn default() -> Self { Self::new() }
}

impl PlaylistService {
    pub fn new() -> Self {
        let base_href = get_base_href();
        Self {
            mapper_api_path: concat_path_leading_slash(&base_href, "api/v1/mapper"),
            api_base: concat_path_leading_slash(&base_href, "api/v1"),
            target_update_api_path: concat_path_leading_slash(&base_href, "api/v1/playlist/update"),
            playlist_api_live_path: concat_path_leading_slash(&base_href, "api/v1/playlist/live"),
            playlist_api_vod_path: concat_path_leading_slash(&base_href, "api/v1/playlist/vod"),
            playlist_api_series_path: concat_path_leading_slash(&base_href, "api/v1/playlist/series"),
            playlist_api_resolve_url_path: concat_path_leading_slash(&base_href, "api/v1/playlist/resolve_url"),
            playlist_api_epg_path: concat_path_leading_slash(&base_href, "api/v1/playlist/epg"),
            playlist_api_series_info_path: concat_path_leading_slash(&base_href, "api/v1/playlist/series_info"),
            playlist_api_episode_info_path: concat_path_leading_slash(&base_href, "api/v1/playlist/series/episode"),
        }
    }
    fn mapper_path(&self, target: &str) -> String {
        format!("{}/{}", self.mapper_api_path, String::from(web_sys::js_sys::encode_uri_component(target)))
    }

    /// Counts of filter texts on the stored channels of the inputs (empty: all inputs).
    pub async fn check_filters(&self, target: Option<String>, filters: Vec<String>) -> Result<FilterCheckResultDto, Error> {
        request_post::<FilterCheckRequestDto, FilterCheckResultDto>(
            &format!("{}/filter-check", self.api_base),
            FilterCheckRequestDto { target, filters },
            None,
            None,
        )
        .await?
        .ok_or(Error::RequestError)
    }

    /// The groups and channels a filter selects from the stored channels.
    pub async fn filter_matches(&self, target: Option<String>, filter: String) -> Result<Vec<FilterMatchGroupDto>, Error> {
        request_post::<FilterMatchesRequestDto, Vec<FilterMatchGroupDto>>(
            &format!("{}/filter-matches", self.api_base),
            FilterMatchesRequestDto { target, filter },
            None,
            None,
        )
        .await?
        .ok_or(Error::RequestError)
    }

    pub async fn get_templates(&self) -> Result<TemplateListDto, Error> {
        request_get::<TemplateListDto>(&format!("{}/templates", self.api_base), None, None).await?.ok_or(Error::RequestError)
    }

    pub async fn edit_templates(&self, edit: TemplateEditDto) -> Result<TemplateListDto, Error> {
        request_post::<TemplateEditDto, TemplateListDto>(&format!("{}/templates", self.api_base), edit, None, None)
            .await?
            .ok_or(Error::RequestError)
    }

    pub async fn get_mapper(&self, target: &str) -> Result<MapperStateDto, Error> {
        request_get::<MapperStateDto>(&self.mapper_path(target), None, None).await?.ok_or(Error::RequestError)
    }

    pub async fn save_mapper(
        &self,
        target: &str,
        revision: String,
        groups: Vec<MapperGroupDto>,
    ) -> Result<MapperStateDto, Error> {
        request_post::<MapperSaveDto, MapperStateDto>(
            &self.mapper_path(target),
            MapperSaveDto { revision, groups },
            None,
            None,
        )
        .await?
        .ok_or(Error::RequestError)
    }

    /// Channels of an input as stored by the last playlist update.
    pub async fn get_input_live_channels(&self, input_id: u16) -> Result<Vec<UiPlaylistItem>, Error> {
        let request = PlaylistRequest::Input(input_id);
        request_post::<&PlaylistRequest, Vec<UiPlaylistItem>>(
            &self.playlist_api_live_path,
            &request,
            None,
            Some(Encoding::Cbor),
        )
        .await
        .map(Option::unwrap_or_default)
    }

    pub async fn update_targets(&self, targets: &[&str]) -> bool {
        request_post::<&[&str], ()>(&self.target_update_api_path, targets, None, None)
            .await
            .map_or_else(|_err| false, |_| true)
    }

    pub async fn get_playlist_categories(
        &self,
        playlist_request: &PlaylistRequest,
    ) -> Option<Rc<UiPlaylistCategories>> {
        let (live_res, vod_res, series_res) = join!(
            request_post::<&PlaylistRequest, Vec<UiPlaylistItem>>(
                &self.playlist_api_live_path,
                playlist_request,
                None,
                Some(Encoding::Cbor),
            ),
            request_post::<&PlaylistRequest, Vec<UiPlaylistItem>>(
                &self.playlist_api_vod_path,
                playlist_request,
                None,
                Some(Encoding::Cbor),
            ),
            request_post::<&PlaylistRequest, Vec<UiPlaylistItem>>(
                &self.playlist_api_series_path,
                playlist_request,
                None,
                Some(Encoding::Cbor),
            ),
        );

        let live = live_res.map_or_else(
            |err| {
                error!("Failed to fetch live playlist: {err}");
                None
            },
            |r| r.map(|resp| to_ui_playlist_groups(resp, XtreamCluster::Live)),
        );
        let vod = vod_res.map_or_else(
            |err| {
                error!("Failed to fetch vod playlist: {err}");
                None
            },
            |r| r.map(|resp| to_ui_playlist_groups(resp, XtreamCluster::Video)),
        );
        let series = series_res.map_or_else(
            |err| {
                error!("Failed to fetch series playlist: {err}");
                None
            },
            |r| r.map(|resp| to_ui_playlist_groups(resp, XtreamCluster::Series)),
        );

        if live.is_some() || vod.is_some() || series.is_some() {
            return Some(Rc::new(UiPlaylistCategories { live, vod, series }));
        }
        None
    }

    pub async fn resolve_url(&self, request: PlaylistUrlResolveRequest) -> Option<String> {
        if let PlaylistUrlResolveRequest::Provider { url, .. } = &request {
            if !url.starts_with(shared::utils::PROVIDER_SCHEME_PREFIX) {
                return Some(url.to_string());
            }
        }

        request_post::<&PlaylistUrlResolveRequest, String>(
            &self.playlist_api_resolve_url_path,
            &request,
            None,
            Some(Encoding::Text),
        )
        .await
        .unwrap_or_else(|err| {
            error!("{err}");
            None
        })
    }

    pub async fn get_playlist_epg(&self, request: PlaylistEpgRequest) -> Option<EpgTv> {
        match request_post::<&PlaylistEpgRequest, Vec<EpgChannel>>(
            &self.playlist_api_epg_path,
            &request,
            None,
            Some(Encoding::Cbor),
        )
        .await
        {
            Ok(channels) => channels.map(EpgTv::new),
            Err(err) => {
                error!("{err}");
                None
            }
        }
    }

    pub async fn get_series_info(
        &self,
        pli: &Rc<UiPlaylistItem>,
        playlist_request: &PlaylistRequest,
    ) -> Option<SeriesStreamProperties> {
        let path = format!("{}/{}/{}", self.playlist_api_series_info_path, pli.virtual_id, pli.provider_id);
        request_post::<&PlaylistRequest, XtreamSeriesInfoDoc>(&path, playlist_request, None, Some(Encoding::Cbor))
            .await
            .map_or_else(
                |err| {
                    error!("{err}");
                    None
                },
                |response| response.as_ref().map(|doc| SeriesStreamProperties::from_info_doc(doc, pli.virtual_id)),
            )
    }

    pub async fn get_episode(&self, virtual_id: u32, playlist_request: &PlaylistRequest) -> Option<UiPlaylistItem> {
        let path = format!("{}/{virtual_id}", self.playlist_api_episode_info_path);
        request_post::<&PlaylistRequest, UiPlaylistItem>(&path, playlist_request, None, None).await.unwrap_or_else(
            |err| {
                error!("{err}");
                None
            },
        )
    }
}

fn to_ui_playlist_groups(list: Vec<UiPlaylistItem>, xtream_cluster: XtreamCluster) -> Vec<Rc<UiPlaylistGroup>> {
    let mut groups = IndexMap::new();
    list.into_iter().for_each(|item| {
        let group_id = item.group.clone();
        let group = groups.entry(group_id).or_insert_with(|| UiPlaylistGroup {
            id: item.category_id,
            title: item.group.clone(),
            channels: vec![],
            xtream_cluster,
        });
        group.channels.push(Rc::new(item));
    });
    groups.into_iter().map(|(_, v)| Rc::new(v)).collect::<Vec<_>>()
}
