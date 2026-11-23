use crate::internal::grid::manager::manager::Manager;
use crate::internal::grid::connection::{
    Connection, DebugArg,
    wsutil,
};
use crate::internal::grid::grid::NetConn;
use crate::internal::grid::msg::{ConnectReq, HandlerID, Message, OP_CONNECT};
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::grid::debug::DebugMsg;
use crate::internal::grid::errors::MuxProtoError;
use crate::internal::grid::handlers::{SingleHandlerFn, StreamHandler, make_sub_handler_id, make_zero_sub_handler_id};

impl Manager {
    pub(crate) async fn incoming_conn(self: &Arc<Self>, ctx: Ctx, connection: NetConn, remote_addr: String) {
        // We manage our own deadlines.
        // TODO(port): deadlineconn::Unwrap -- grid::NetConn is an async stream that is never a (sync) DeadlineConn wrapper.
        let mut connection = connection;
        // defer conn.Close() => dropped on return

        let (remote, c_req) = match self.read_connect(&mut connection).await {
            Ok(value) => value,
            Err(error) => {
                self.write_err(&ctx, &remote_addr, &mut connection, Some(error)).await;
                return;
            }
        };
        let result = remote.handle_incoming(ctx.clone(), &mut connection, c_req).await;
        self.write_err(&ctx, &remote_addr, &mut connection, result.err()).await;
    }

    // Reads the connect request of an incoming connection and checks who sends it.
    async fn read_connect(&self, conn: &mut NetConn) -> Result<(Arc<Connection>, ConnectReq)> {
        let (msg, _) = wsutil::read_client_data(conn).await.map_err(|error| anyhow!("reading connect: {error}"))?;

        let mut message_ = Message::default();
        message_.parse(&msg).map_err(|error| anyhow!("error parsing grid connect: {error}"))?;
        if message_.op != OP_CONNECT {
            return Err(anyhow!("unexpected connect op: {}", message_.op));
        }
        let mut c_req = ConnectReq::default();
        let payload = message_.payload.as_deref().unwrap_or(&[]);
        c_req.unmarshal_msg(payload).map_err(|error| anyhow!("error parsing connectReq: {error}"))?;
        let Some(remote) = self.targets.get(&c_req.host).cloned() else {
            return Err(anyhow!("unknown incoming host: {}", c_req.host));
        };
        let diff = match SystemTime::now().duration_since(c_req.time) {
            Ok(value) => value,
            Err(error) => error.duration(),
        };
        if diff > Duration::from_mins(5) {
            return Err(anyhow!("time difference too large between servers: {diff:?}"));
        }
        (self.auth_token)(&c_req.token).map_err(|error| anyhow!("auth token: {error}"))?;
        Ok((remote, c_req))
    }
}

impl Manager {
    // Connection will return the connection for the specified host.
    // If the host does not exist nil will be returned.
    pub fn connection(&self, host: &str) -> Option<Arc<Connection>> {
        self.targets.get(host).cloned()
    }

    // RegisterSingleHandler will register a stateless handler that serves
    // []byte -> ([]byte, error) requests.
    // subroutes are joined with "/" to a single subroute.
    pub fn register_single_handler(&self, id: HandlerID, handler: SingleHandlerFn, subroute: &[&str]) -> Result<()> {
        if !id.valid() {
            return Err(anyhow::Error::new(MuxProtoError::UnknownHandler));
        }
        let route = subroute.join("/");

        let mut hs = self.handlers.write();
        if subroute.is_empty() {
            if hs.has_any(id) && !id.is_test_handler() {
                return Err(anyhow!("handler {}: {}", id.string(), MuxProtoError::HandlerAlreadyExists));
            }

            hs.single[id.0 as usize] = Some(handler);
            return Ok(());
        }
        let sub_id = make_sub_handler_id(id, &route);
        if hs.has_subhandler(sub_id) && !id.is_test_handler() {
            return Err(anyhow!("handler {}, subroute:{}: {}", id.string(), route, MuxProtoError::HandlerAlreadyExists));
        }
        hs.sub_single.insert(sub_id, handler.clone());
        // Copy so clients can also pick it up for other subpaths.
        hs.sub_single.insert(make_zero_sub_handler_id(id), handler);
        Ok(())
    }

    /*
    // RegisterStateless will register a stateless handler that serves
    // []byte -> stream of ([]byte, error) requests.
    func (m *Manager) RegisterStateless(id HandlerID, h StatelessHandler) error {
        if !id.valid() {
            return ErrUnknownHandler
        }
        if m.handlers.hasAny(id) && !id.isTestHandler() {
            return ErrHandlerAlreadyExists
        }

        m.handlers.stateless[id] = &h
        return nil
    }
    */

    // RegisterStreamingHandler will register a stateless handler that serves
    // two-way streaming requests.
    pub fn register_streaming_handler(&self, id: HandlerID, handler: StreamHandler) -> Result<()> {
        if !id.valid() {
            return Err(anyhow::Error::new(MuxProtoError::UnknownHandler));
        }
        let mut hs = self.handlers.write();
        if handler.subroute == "" {
            if hs.has_any(id) && !id.is_test_handler() {
                return Err(anyhow::Error::new(MuxProtoError::HandlerAlreadyExists));
            }
            hs.streams[id.0 as usize] = Some(Arc::new(handler));
            return Ok(());
        }
        let sub_id = make_sub_handler_id(id, &handler.subroute);
        if hs.has_subhandler(sub_id) && !id.is_test_handler() {
            return Err(anyhow::Error::new(MuxProtoError::HandlerAlreadyExists));
        }
        let handler = Arc::new(handler);
        hs.sub_streams.insert(sub_id, handler.clone());
        // Copy so clients can also pick it up for other subpaths.
        hs.sub_streams.insert(make_zero_sub_handler_id(id), handler);
        Ok(())
    }

    // HostName returns the name of the local host.
    pub fn host_name(&self) -> String {
        self.local.clone()
    }

    // Targets returns the names of all remote targets.
    pub fn targets(&self) -> Vec<String> {
        let mut res = vec![];
        for k in self.targets.keys() {
            res.push(k.clone());
        }
        res
    }

    // debugMsg should *only* be used by tests.
    //
    //lint:ignore U1000 This is used by tests.
    pub fn debug_msg(&self, message: DebugMsg, args: &[DebugArg]) {
        for target in self.targets.values() {
            target.debug_msg(message, args);
        }
    }

    // ConnStats returns the connection statistics for all connections.
    pub fn conn_stats(&self) -> crate::admin_types::RPCMetrics {
        let mut res = crate::admin_types::RPCMetrics::default();
        for target in self.targets.values() {
            let stats = target.stats();
            res.merge(&stats);
        }
        res
    }
}
