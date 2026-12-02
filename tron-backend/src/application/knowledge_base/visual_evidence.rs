//! ACL checked Resource bytes. Default-off gate precedes all image storage IO.
use super::*;
use std::{collections::BTreeSet, io};
#[derive(Debug)]
pub struct KnowledgeBaseVisualEvidence {
    pub resource_code: String,
    pub source_reference: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}
#[derive(Debug, Default)]
pub struct KnowledgeBaseVisualContext {
    pub evidence: Vec<KnowledgeBaseVisualEvidence>,
    pub warnings: Vec<String>,
}
struct BoundedBytes(Vec<u8>);
impl io::Write for BoundedBytes {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(data.len()) > 20 * 1024 * 1024 {
            return Err(io::Error::other("visual resource exceeds 20 MiB"));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl KnowledgeBaseService {
    /// Load registered KB images requested explicitly by resource code after verifying
    /// user/workspace/agent grants, fidelity status, and the visual context flag.
    pub fn visual_evidence_for_resource_codes(
        &self,
        user: &str,
        workspace: &str,
        agent: &str,
        resource_codes: &[String],
    ) -> Result<KnowledgeBaseVisualContext, KnowledgeBaseError> {
        let allowed = self.allowed(user, workspace, agent)?;
        if !self.visual_context_enabled() {
            return Ok(KnowledgeBaseVisualContext {
                evidence: vec![],
                warnings: vec!["knowledge.base.image_only_context_disabled".into()],
            });
        }
        let mut output = KnowledgeBaseVisualContext::default();
        let mut seen = BTreeSet::new();
        let mut total = 0usize;
        for raw_code in resource_codes {
            let code = raw_code.trim();
            if code.is_empty() || !seen.insert(code.to_owned()) {
                continue;
            }
            if output.evidence.len() >= 4 {
                output
                    .warnings
                    .push("knowledge.base.visual_evidence_image_limit".into());
                break;
            }
            let doc = self
                .allowed(user, workspace, agent)?
                .into_iter()
                .flat_map(|kb| kb.documents.into_iter())
                .find(|d| {
                    !super::fidelity::blocked(d)
                        && d.parsing_artifact
                            .as_ref()
                            .is_some_and(|a| a.image_resource_codes.iter().any(|r| r == code))
                })
                .ok_or(KnowledgeBaseError::Forbidden)?;
            let source_reference = format!("[文档:{} ID:{} 图片资源:{}]", doc.name, doc.id, code);
            self.load_registered_image(user, code, source_reference, &mut total, &mut output)?;
        }
        let _ = allowed;
        output.warnings.sort();
        output.warnings.dedup();
        Ok(output)
    }

    fn load_registered_image(
        &self,
        user: &str,
        code: &str,
        source_reference: String,
        total: &mut usize,
        output: &mut KnowledgeBaseVisualContext,
    ) -> Result<(), KnowledgeBaseError> {
        let resources = &self.resources;
        let (_, record) = match resources.download_binary_to_file(
            user,
            ResourceBinaryDownloadCommand {
                workspace_code: "PLATFORM".into(),
                resource_code: code.into(),
            },
        ) {
            Ok(value) => value,
            Err(crate::domain::resource::ResourceError::Forbidden) => {
                return Err(KnowledgeBaseError::Forbidden);
            }
            Err(_) => {
                output.warnings.push(
                    crate::shared::i18n_message::MessageText::new(
                        "knowledge.base.visual_evidence_read_failed",
                    )
                    .arg("code", code)
                    .encode(),
                );
                return Ok(());
            }
        };
        if record.byte_size > 20 * 1024 * 1024 {
            output.warnings.push(
                crate::shared::i18n_message::MessageText::new(
                    "knowledge.base.visual_evidence_too_large",
                )
                .arg("code", code)
                .encode(),
            );
            return Ok(());
        }
        let mut bytes = BoundedBytes(Vec::new());
        if resources
            .download_binary_storage(&record, &mut bytes)
            .is_err()
        {
            output
                .warnings
                .push("knowledge.base.visual_evidence_read_failed".into());
            return Ok(());
        }
        *total = total.saturating_add(bytes.0.len());
        if *total > 32 * 1024 * 1024 {
            output.warnings.push(
                crate::shared::i18n_message::MessageText::new(
                    "knowledge.base.visual_evidence_total_limit",
                )
                .encode(),
            );
            return Ok(());
        }
        let mime = if bytes.0.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if bytes.0.starts_with(&[0xff, 0xd8, 0xff]) {
            "image/jpeg"
        } else if bytes.0.starts_with(b"RIFF") && bytes.0.get(8..12) == Some(b"WEBP".as_slice()) {
            "image/webp"
        } else {
            output.warnings.push(
                crate::shared::i18n_message::MessageText::new(
                    "knowledge.base.visual_evidence_format_unsupported",
                )
                .arg("code", code)
                .encode(),
            );
            return Ok(());
        };
        output.evidence.push(KnowledgeBaseVisualEvidence {
            resource_code: code.into(),
            source_reference,
            mime_type: mime.into(),
            bytes: bytes.0,
        });
        Ok(())
    }
}
