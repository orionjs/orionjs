//! The parsed documents of the query texts that requests send, kept between requests: apps send
//! the same few queries over and over, and parsing them took about a fifth of a service's CPU.
//!
//! Only the parse is kept. async-graphql still checks each request's document against its
//! schema's limits and validates it (validation reads the variables' values), and the
//! [`crate::Apollo`] extension still adjusts each request's own copy of it.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use async_graphql::Request;
use async_graphql::parser::types::ExecutableDocument;

/// Distinct query texts kept; the least recently used one goes when it is full.
const MAX_DOCUMENTS: usize = 1000;

/// Longer query texts are parsed every time instead of kept.
const MAX_QUERY_BYTES: usize = 64 * 1024;

static DOCUMENTS: LazyLock<Mutex<Documents>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Documents {
    entries: HashMap<String, Entry>,
    /// Counts the uses, to find the least recently used document.
    clock: u64,
}

struct Entry {
    document: Arc<ExecutableDocument>,
    used: u64,
}

impl Documents {
    fn get(&mut self, query: &str) -> Option<Arc<ExecutableDocument>> {
        self.clock += 1;
        let entry = self.entries.get_mut(query)?;
        entry.used = self.clock;
        Some(Arc::clone(&entry.document))
    }

    fn insert(&mut self, query: String, document: Arc<ExecutableDocument>) {
        if self.entries.len() >= MAX_DOCUMENTS && !self.entries.contains_key(&query) {
            let oldest = self.entries.iter().min_by_key(|(_, entry)| entry.used).map(|(query, _)| query.clone());
            if let Some(oldest) = oldest {
                self.entries.remove(&oldest);
            }
        }
        self.clock += 1;
        self.entries.insert(query, Entry { document, used: self.clock });
    }
}

fn documents() -> MutexGuard<'static, Documents> {
    DOCUMENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Gives `request` the parsed document of its query text, parsing each text once. A text that
/// doesn't parse is left as it is, for async-graphql to answer its error.
pub(crate) fn set_parsed_query(request: &mut Request) {
    if request.query.len() > MAX_QUERY_BYTES {
        return;
    }
    let cached = documents().get(&request.query);
    if let Some(document) = cached {
        request.set_parsed_query(ExecutableDocument::clone(&document));
        return;
    }
    if let Ok(document) = request.parsed_query() {
        let document = Arc::new(document.clone());
        documents().insert(request.query.clone(), document);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(query: &str) -> Arc<ExecutableDocument> {
        Arc::new(async_graphql::parser::parse_query(query).unwrap())
    }

    #[test]
    fn drops_the_least_recently_used_document_when_full() {
        let mut documents = Documents::default();
        for index in 0..MAX_DOCUMENTS {
            documents.insert(format!("{{ a{index} }}"), parse("{ a }"));
        }
        assert!(documents.get("{ a0 }").is_some());

        documents.insert("{ b }".to_string(), parse("{ b }"));

        assert_eq!(documents.entries.len(), MAX_DOCUMENTS);
        assert!(documents.get("{ a0 }").is_some());
        assert!(documents.get("{ a1 }").is_none());
        assert!(documents.get("{ b }").is_some());
    }

    #[test]
    fn keeps_only_documents_that_parse() {
        let query = "{ keepsOnlyDocumentsThatParse }";
        let mut request = Request::new(query);
        set_parsed_query(&mut request);
        assert!(documents().get(query).is_some());

        let mut request = Request::new("{ keepsOnlyDocumentsThatParse ");
        set_parsed_query(&mut request);
        assert!(documents().get("{ keepsOnlyDocumentsThatParse ").is_none());
    }
}
