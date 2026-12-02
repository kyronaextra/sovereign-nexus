//! gRPC surface. Requests arrive already wire-checked by `parser::StrictCodec`; handlers re-encode
//! (byte-identical, because canonical) and run the full parser + symmetry pipeline.

use prost::Message;
use std::sync::Arc;
use tonic::{Request, Response, Status};

use crate::pb::janus_server::Janus;
use crate::pb::{Receipt, RegisterDecreeResponse, SettlementProposal, W4RomanDecree};
use crate::vault::Vault;

pub struct JanusService {
    pub vault: Arc<Vault>,
}

#[tonic::async_trait]
impl Janus for JanusService {
    async fn register_decree(&self, req: Request<W4RomanDecree>) -> Result<Response<RegisterDecreeResponse>, Status> {
        let raw = req.into_inner().encode_to_vec();
        Ok(Response::new(self.vault.register_decree_bytes(&raw).await))
    }

    async fn verify_and_settle(&self, req: Request<SettlementProposal>) -> Result<Response<Receipt>, Status> {
        let raw = req.into_inner().encode_to_vec();
        Ok(Response::new(self.vault.verify_and_settle_bytes(&raw).await))
    }
}
