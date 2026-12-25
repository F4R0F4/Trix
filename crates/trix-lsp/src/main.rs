mod analysis;
mod completion;
mod position;

use std::error::Error;

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument,
    Notification as _, PublishDiagnostics,
};
use lsp_types::request::{Completion, Formatting, GotoDefinition, HoverRequest};
use lsp_types::{
    CompletionOptions, HoverProviderCapability, OneOf, PublishDiagnosticsParams,
    ServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind,
};

use crate::analysis::AnalysisState;

fn main() -> Result<(), Box<dyn Error + Sync + Send>> {
    let (connection, io_threads) = Connection::stdio();

    let server_capabilities = serde_json::to_value(ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        definition_provider: Some(OneOf::Left(true)),
        completion_provider: Some(CompletionOptions {
            trigger_characters: Some(vec![":".to_string(), ".".to_string()]),
            ..Default::default()
        }),
        document_formatting_provider: Some(OneOf::Left(true)),
        ..Default::default()
    })?;

    let _init_params = connection.initialize(server_capabilities)?;
    main_loop(&connection)?;
    drop(connection);
    io_threads.join()?;
    Ok(())
}

fn main_loop(connection: &Connection) -> Result<(), Box<dyn Error + Sync + Send>> {
    let mut state = AnalysisState::new();

    for msg in &connection.receiver {
        match msg {
            Message::Request(req) => {
                if connection.handle_shutdown(&req)? {
                    return Ok(());
                }
                handle_request(connection, &state, req)?;
            }
            Message::Notification(not) => {
                let diags = handle_notification(&mut state, not);
                for params in diags {
                    publish_diagnostics(connection, params)?;
                }
            }
            Message::Response(_) => {}
        }
    }

    Ok(())
}

fn handle_request(
    connection: &Connection,
    state: &AnalysisState,
    req: Request,
) -> Result<(), Box<dyn Error + Sync + Send>> {
    if let Some((id, params)) = cast_req::<HoverRequest>(&req) {
        let result = state.hover(&params.text_document_position_params.text_document.uri, params.text_document_position_params.position);
        let resp = Response::new_ok(id, result);
        connection.sender.send(Message::Response(resp))?;
        return Ok(());
    }

    if let Some((id, params)) = cast_req::<GotoDefinition>(&req) {
        let result = state.goto_definition(
            &params.text_document_position_params.text_document.uri,
            params.text_document_position_params.position,
        );
        let resp = Response::new_ok(id, result);
        connection.sender.send(Message::Response(resp))?;
        return Ok(());
    }

    if let Some((id, params)) = cast_req::<Completion>(&req) {
        let result = state.completion(
            &params.text_document_position.text_document.uri,
            params.text_document_position.position,
        );
        let resp = Response::new_ok(id, result);
        connection.sender.send(Message::Response(resp))?;
        return Ok(());
    }

    if let Some((id, params)) = cast_req::<Formatting>(&req) {
        let edits = state.format(&params.text_document.uri);
        let resp = Response::new_ok(id, edits);
        connection.sender.send(Message::Response(resp))?;
        return Ok(());
    }

    let resp = Response::new_err(
        req.id,
        ErrorCode::MethodNotFound as i32,
        format!("Método LSP não suportado: {}", req.method),
    );
    connection.sender.send(Message::Response(resp))?;
    Ok(())
}

fn handle_notification(
    state: &mut AnalysisState,
    not: Notification,
) -> Vec<PublishDiagnosticsParams> {
    if let Some(params) = cast_not::<DidOpenTextDocument>(&not) {
        return state.did_open(&params.text_document.uri, params.text_document.text);
    }

    if let Some(params) = cast_not::<DidChangeTextDocument>(&not) {
        if let Some(last_change) = params.content_changes.into_iter().last() {
            return state.did_change(&params.text_document.uri, last_change.text);
        }
        return Vec::new();
    }

    if let Some(params) = cast_not::<DidSaveTextDocument>(&not) {
        return state.did_save(&params.text_document.uri, params.text);
    }

    if let Some(params) = cast_not::<DidCloseTextDocument>(&not) {
        return state.did_close(&params.text_document.uri);
    }

    Vec::new()
}

fn publish_diagnostics(
    connection: &Connection,
    params: PublishDiagnosticsParams,
) -> Result<(), Box<dyn Error + Sync + Send>> {
    let not = Notification::new(PublishDiagnostics::METHOD.to_string(), params);
    connection.sender.send(Message::Notification(not))?;
    Ok(())
}

fn cast_req<R>(req: &Request) -> Option<(lsp_server::RequestId, R::Params)>
where
    R: lsp_types::request::Request,
    R::Params: serde::de::DeserializeOwned,
{
    if req.method != R::METHOD {
        return None;
    }
    let params = serde_json::from_value(req.params.clone()).ok()?;
    Some((req.id.clone(), params))
}

fn cast_not<N>(not: &Notification) -> Option<N::Params>
where
    N: lsp_types::notification::Notification,
    N::Params: serde::de::DeserializeOwned,
{
    if not.method != N::METHOD {
        return None;
    }
    serde_json::from_value(not.params.clone()).ok()
}
