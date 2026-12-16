use codeview_model::SourceLocation;
use lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyIncomingCallsParams, CallHierarchyItem,
    CallHierarchyOutgoingCall, CallHierarchyOutgoingCallsParams, CallHierarchyPrepareParams,
    Location, PartialResultParams, Range, TypeHierarchyItem, TypeHierarchyPrepareParams,
    TypeHierarchySubtypesParams, TypeHierarchySupertypesParams, Uri, WorkDoneProgressParams,
};

use super::{
    RequestError,
    failure::Failure,
    mapper::LocationMapper,
    query::{QueryExecution, QueryLocations},
};

#[derive(Debug, Clone, Copy)]
pub(super) enum CallDirection {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum TypeDirection {
    Supertypes,
    Subtypes,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum HierarchyDirection {
    Calls(CallDirection),
    Types(TypeDirection),
}

enum PreparedHierarchy {
    Calls(CallDirection, Vec<CallHierarchyItem>),
    Types(TypeDirection, Vec<TypeHierarchyItem>),
}

struct CallTarget {
    destination: Location,
    caller_uri: Uri,
    ranges: Vec<Range>,
}

impl QueryExecution<'_> {
    pub(crate) async fn hierarchy(
        &self,
        direction: HierarchyDirection,
    ) -> Result<QueryLocations, Failure> {
        match self.prepare(direction).await? {
            PreparedHierarchy::Calls(direction, items) => {
                let targets = self.call_targets(direction, items).await?;
                self.map_calls(targets).await
            }
            PreparedHierarchy::Types(direction, items) => {
                let targets = self.type_targets(direction, items).await?;
                self.map_targets(targets).await.map(Into::into)
            }
        }
    }

    async fn prepare(
        &self,
        direction: HierarchyDirection,
    ) -> Result<PreparedHierarchy, RequestError> {
        match direction {
            HierarchyDirection::Calls(direction) => {
                let items: Option<Vec<CallHierarchyItem>> = self
                    .rpc(
                        "textDocument/prepareCallHierarchy",
                        CallHierarchyPrepareParams {
                            text_document_position_params: self.position_params(),
                            work_done_progress_params: WorkDoneProgressParams::default(),
                        },
                    )
                    .await?;
                Ok(PreparedHierarchy::Calls(
                    direction,
                    items.unwrap_or_default(),
                ))
            }
            HierarchyDirection::Types(direction) => {
                let items: Option<Vec<TypeHierarchyItem>> = self
                    .rpc(
                        "textDocument/prepareTypeHierarchy",
                        TypeHierarchyPrepareParams {
                            text_document_position_params: self.position_params(),
                            work_done_progress_params: WorkDoneProgressParams::default(),
                        },
                    )
                    .await?;
                Ok(PreparedHierarchy::Types(
                    direction,
                    items.unwrap_or_default(),
                ))
            }
        }
    }

    async fn call_targets(
        &self,
        direction: CallDirection,
        items: Vec<CallHierarchyItem>,
    ) -> Result<Vec<CallTarget>, RequestError> {
        let mut targets = Vec::new();
        for item in items {
            match direction {
                CallDirection::Incoming => {
                    let calls: Option<Vec<CallHierarchyIncomingCall>> = self
                        .rpc(
                            "callHierarchy/incomingCalls",
                            CallHierarchyIncomingCallsParams {
                                item,
                                work_done_progress_params: WorkDoneProgressParams::default(),
                                partial_result_params: PartialResultParams::default(),
                            },
                        )
                        .await?;
                    for call in calls.unwrap_or_default() {
                        let from = call.from;
                        targets.push(CallTarget {
                            caller_uri: from.uri.clone(),
                            destination: Location {
                                uri: from.uri,
                                range: from.selection_range,
                            },
                            ranges: call.from_ranges,
                        });
                    }
                }
                CallDirection::Outgoing => {
                    let caller_uri = item.uri.clone();
                    let calls: Option<Vec<CallHierarchyOutgoingCall>> = self
                        .rpc(
                            "callHierarchy/outgoingCalls",
                            CallHierarchyOutgoingCallsParams {
                                item,
                                work_done_progress_params: WorkDoneProgressParams::default(),
                                partial_result_params: PartialResultParams::default(),
                            },
                        )
                        .await?;
                    for call in calls.unwrap_or_default() {
                        let to = call.to;
                        targets.push(CallTarget {
                            caller_uri: caller_uri.clone(),
                            destination: Location {
                                uri: to.uri,
                                range: to.selection_range,
                            },
                            ranges: call.from_ranges,
                        });
                    }
                }
            }
        }
        Ok(targets)
    }

    async fn map_calls(&self, targets: Vec<CallTarget>) -> Result<QueryLocations, Failure> {
        let mut mapper = LocationMapper::new(self.session);
        let mut destinations = Vec::with_capacity(targets.len());
        let mut call_sites = Vec::with_capacity(targets.len());
        for target in targets {
            let item = target.destination;
            destinations.push(mapper.convert(item.uri, item.range).await?);
            let mut sites = Vec::with_capacity(target.ranges.len());
            for range in target.ranges {
                sites.push(mapper.convert(target.caller_uri.clone(), range).await?);
            }
            call_sites.push(sites);
        }
        Ok(QueryLocations {
            destinations,
            call_sites,
        })
    }

    async fn type_targets(
        &self,
        direction: TypeDirection,
        items: Vec<TypeHierarchyItem>,
    ) -> Result<Vec<(Uri, Range)>, RequestError> {
        let mut targets = Vec::new();
        for item in items {
            let related: Option<Vec<TypeHierarchyItem>> = match direction {
                TypeDirection::Supertypes => {
                    self.rpc(
                        "typeHierarchy/supertypes",
                        TypeHierarchySupertypesParams {
                            item,
                            work_done_progress_params: WorkDoneProgressParams::default(),
                            partial_result_params: PartialResultParams::default(),
                        },
                    )
                    .await?
                }
                TypeDirection::Subtypes => {
                    self.rpc(
                        "typeHierarchy/subtypes",
                        TypeHierarchySubtypesParams {
                            item,
                            work_done_progress_params: WorkDoneProgressParams::default(),
                            partial_result_params: PartialResultParams::default(),
                        },
                    )
                    .await?
                }
            };
            targets.extend(
                related
                    .unwrap_or_default()
                    .into_iter()
                    .map(|item| (item.uri, item.selection_range)),
            );
        }
        Ok(targets)
    }

    async fn map_targets(
        &self,
        targets: Vec<(Uri, Range)>,
    ) -> Result<Vec<SourceLocation>, Failure> {
        let mut mapper = LocationMapper::new(self.session);
        let mut locations = Vec::with_capacity(targets.len());
        for (uri, range) in targets {
            locations.push(mapper.convert(uri, range).await?);
        }
        Ok(locations)
    }
}
