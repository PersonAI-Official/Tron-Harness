use async_trait::async_trait;
use eliteforge_agent_core as fw;

/// Default no-op long-term memory backend used when no external memory
/// capability pack provides a concrete `fw::LongTermMemory` implementation.
pub(crate) struct NoopLongTermMemory;

#[async_trait]
impl fw::LongTermMemory for NoopLongTermMemory {
    async fn get(&self, _namespace: &str, _id: &str) -> Result<fw::MemoryEntry, fw::MemoryError> {
        Err(fw::MemoryError::NotFound)
    }

    async fn search(
        &self,
        _namespace: &str,
        _query: &fw::MemoryQuery,
    ) -> Result<Vec<fw::MemoryEntry>, fw::MemoryError> {
        Ok(Vec::new())
    }

    async fn save(
        &self,
        _namespace: &str,
        _value: &fw::MemoryWrite,
        _expected: Option<&str>,
    ) -> Result<fw::MemoryEntry, fw::MemoryError> {
        Err(fw::MemoryError::Invalid(
            "long-term memory is not configured".into(),
        ))
    }

    async fn delete(
        &self,
        _namespace: &str,
        _id: &str,
        _expected: &str,
    ) -> Result<(), fw::MemoryError> {
        Err(fw::MemoryError::NotFound)
    }
}
