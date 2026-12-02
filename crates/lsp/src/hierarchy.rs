use codeview_model::SourceLocation;
use lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyIncomingCallsParams, CallHierarchyItem,
    CallHierarchyOutgoingCall, CallHierarchyOutgoingCallsParams, CallHierarchyPrepareParams,
    PartialResultParams, Range, TypeHierarchyItem, TypeHierarchyPrepareParams,
    TypeHierarchySubtypesParams, TypeHierarchySupertypesParams, Uri, WorkDoneProgressParams,
};

use crate::{RequestError, failure::Failure, mapper::LocationMapper, query::QueryExecution};

#[derive(Debug, Clone, Copy)]
pub(crate) enum CallDirection {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum TypeDirection {
    Supertypes,
    Subtypes,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum HierarchyDirection {
    Calls(CallDirection),
    Types(TypeDirection),
}

enum PreparedHierarchy {
    Calls(CallDirection, Vec<CallHierarchyItem>),
    Types(TypeDirection, Vec<TypeHierarchyItem>),
}

impl QueryExecution<'_> {
    pub(crate) async fn hierarchy(
        &self,
        direction: HierarchyDirection,
    ) -> Result<Vec<SourceLocation>, Failure> {
        let targets = match self.prepare(direction).await? {
            PreparedHierarchy::Calls(direction, items) => {
                self.call_targets(direction, items).await?
            }
            PreparedHierarchy::Types(direction, items) => {
                self.type_targets(direction, items).await?
            }
        };
        self.map_targets(targets).await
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
    ) -> Result<Vec<(Uri, Range)>, RequestError> {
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
                    targets.extend(calls.unwrap_or_default().into_iter().map(|call| {
                        let from = call.from;
                        (from.uri, from.selection_range)
                    }));
                }
                CallDirection::Outgoing => {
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
                    targets.extend(calls.unwrap_or_default().into_iter().map(|call| {
                        let to = call.to;
                        (to.uri, to.selection_range)
                    }));
                }
            }
        }
        Ok(targets)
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
