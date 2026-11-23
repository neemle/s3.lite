use crate::cmd::*;
use crate::prelude::*;
use crate::internal::jwt as xjwt;
use crate::pkg::net as xnet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use crate::internal::{config, grid, logger};
use crate::admin_types;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio_util::sync::CancellationToken;
use std::collections::HashMap;
use futures::future::{BoxFuture, FutureExt};
use crate::cmd::rest_kit::{RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
use http::{Method, StatusCode};

// closeNotifier is itself a ReadCloser that will notify when either an error occurs or
// the Close() function is called.
pub(crate) struct CloseNotifier {
    pub rc: Box<dyn AsyncRead + Unpin + Send>,
    pub done: Option<CancellationToken>,
}

impl AsyncRead for CloseNotifier {
    // func (c *closeNotifier) Read(p []byte) (n int, err error)
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        let polled = Pin::new(&mut self.rc).poll_read(cx, buffer);
        match &polled {
            Poll::Ready(Ok(())) => {
                // io.EOF is also an error in Go terms
                if buffer.filled().len() == before && buffer.remaining() > 0
                    && let Some(done) = self.done.take() {
                        done.cancel(); // xioutil.SafeClose(c.done)
                    }
            }
            Poll::Ready(Err(_)) => {
                if let Some(done) = self.done.take() {
                    done.cancel();
                }
            }
            Poll::Pending => {}
        }
        polled
    }
}

impl CloseNotifier {
pub fn close(&mut self) -> Result<()> {
        if let Some(done) = self.done.take() {
            done.cancel(); // xioutil.SafeClose(c.done)
        }
        Ok(()) // c.rc.Close() -- dropped with the notifier
    }
}
