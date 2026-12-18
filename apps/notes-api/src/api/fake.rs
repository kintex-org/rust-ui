//! A deterministic in-process fake of the notes API for tests.
//!
//! [`FakeApi`] implements [`super::Api`] without any I/O: every call is
//! recorded and answered from a scripted queue that the test fills up front
//! ([`FakeApi::push_list`] and friends). A call without a scripted response
//! panics with a clear message, so a test never hangs or depends on timing.
//! Combined with a capturing [`crate::worker::BlockingRunner`], a headless
//! test controls exactly when each response reaches the UI.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use super::{Api, ApiError, NewNote, Note, Page};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One call recorded by the fake, in call order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedRequest {
    /// `list(query, page)`.
    List {
        /// The search query.
        query: String,
        /// The requested page.
        page: u32,
    },
    /// `get(id)`.
    Get {
        /// The requested note id.
        id: u64,
    },
    /// `create(note)`.
    Create {
        /// The submitted payload.
        note: NewNote,
    },
    /// `update(id, note)`.
    Update {
        /// The updated note id.
        id: u64,
        /// The submitted payload.
        note: NewNote,
    },
    /// `delete(id)`.
    Delete {
        /// The deleted note id.
        id: u64,
    },
}

#[derive(Default)]
struct FakeInner {
    log: Vec<RecordedRequest>,
    list: VecDeque<Result<Page<Note>, ApiError>>,
    get: VecDeque<Result<Note, ApiError>>,
    create: VecDeque<Result<Note, ApiError>>,
    update: VecDeque<Result<Note, ApiError>>,
    delete: VecDeque<Result<(), ApiError>>,
}

/// A scripted, in-process [`Api`] implementation.
///
/// Cloning a fake shares the same scripts and log, so a test can hold one
/// handle while the app holds another.
///
/// # Example
///
/// ```rust
/// use notes_api::{Api, FakeApi, Note, Page};
///
/// let fake = FakeApi::new();
/// fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 1)));
/// let page = fake.list("", 1).expect("scripted response");
/// assert_eq!(page.total, 1);
/// assert_eq!(fake.requests().len(), 1);
/// ```
#[derive(Clone, Default)]
pub struct FakeApi {
    inner: Arc<Mutex<FakeInner>>,
}

impl FakeApi {
    /// Creates an empty fake without any scripted responses.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::FakeApi;
    ///
    /// let fake = FakeApi::new();
    /// assert!(fake.requests().is_empty());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Scripts the next `list` response.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{Api, FakeApi, Note, Page};
    ///
    /// let fake = FakeApi::new();
    /// fake.push_list(Ok(Page::new(vec![], 1, 20, 0)));
    /// fake.push_list(Err(notes_api::ApiError::Timeout));
    /// assert!(fake.list("", 1).is_ok());
    /// assert!(fake.list("", 1).is_err());
    /// ```
    pub fn push_list(&self, response: Result<Page<Note>, ApiError>) {
        lock(&self.inner).list.push_back(response);
    }

    /// Scripts the next `get` response.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{Api, FakeApi, Note};
    ///
    /// let fake = FakeApi::new();
    /// fake.push_get(Ok(Note::new(1, "A", "", false)));
    /// assert_eq!(fake.get(1).expect("scripted").id, 1);
    /// ```
    pub fn push_get(&self, response: Result<Note, ApiError>) {
        lock(&self.inner).get.push_back(response);
    }

    /// Scripts the next `create` response.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{Api, FakeApi, NewNote, Note};
    ///
    /// let fake = FakeApi::new();
    /// fake.push_create(Ok(Note::new(9, "A", "", false)));
    /// let note = fake.create(&NewNote::new("A", "", false)).expect("scripted");
    /// assert_eq!(note.id, 9);
    /// ```
    pub fn push_create(&self, response: Result<Note, ApiError>) {
        lock(&self.inner).create.push_back(response);
    }

    /// Scripts the next `update` response.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{Api, FakeApi, NewNote, Note};
    ///
    /// let fake = FakeApi::new();
    /// fake.push_update(Ok(Note::new(1, "B", "", false)));
    /// let note = fake.update(1, &NewNote::new("B", "", false)).expect("scripted");
    /// assert_eq!(note.title, "B");
    /// ```
    pub fn push_update(&self, response: Result<Note, ApiError>) {
        lock(&self.inner).update.push_back(response);
    }

    /// Scripts the next `delete` response.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{Api, FakeApi};
    ///
    /// let fake = FakeApi::new();
    /// fake.push_delete(Ok(()));
    /// assert!(fake.delete(1).is_ok());
    /// ```
    pub fn push_delete(&self, response: Result<(), ApiError>) {
        lock(&self.inner).delete.push_back(response);
    }

    /// Returns every call recorded so far, in call order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{Api, FakeApi, Note, Page, RecordedRequest};
    ///
    /// let fake = FakeApi::new();
    /// fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 1)));
    /// let _ = fake.list("search", 2);
    /// assert_eq!(
    ///     fake.requests(),
    ///     vec![RecordedRequest::List { query: String::from("search"), page: 2 }]
    /// );
    /// ```
    pub fn requests(&self) -> Vec<RecordedRequest> {
        lock(&self.inner).log.clone()
    }

    fn next<T>(queue: &mut VecDeque<Result<T, ApiError>>, what: &str) -> Result<T, ApiError> {
        queue.pop_front().unwrap_or_else(|| {
            panic!("FakeApi: no scripted response for {what}; call push_{what} first")
        })
    }
}

impl Api for FakeApi {
    fn list(&self, query: &str, page: u32) -> Result<Page<Note>, ApiError> {
        let mut inner = lock(&self.inner);
        inner.log.push(RecordedRequest::List {
            query: String::from(query),
            page,
        });
        Self::next(&mut inner.list, "list")
    }

    fn get(&self, id: u64) -> Result<Note, ApiError> {
        let mut inner = lock(&self.inner);
        inner.log.push(RecordedRequest::Get { id });
        Self::next(&mut inner.get, "get")
    }

    fn create(&self, note: &NewNote) -> Result<Note, ApiError> {
        let mut inner = lock(&self.inner);
        inner
            .log
            .push(RecordedRequest::Create { note: note.clone() });
        Self::next(&mut inner.create, "create")
    }

    fn update(&self, id: u64, note: &NewNote) -> Result<Note, ApiError> {
        let mut inner = lock(&self.inner);
        inner.log.push(RecordedRequest::Update {
            id,
            note: note.clone(),
        });
        Self::next(&mut inner.update, "update")
    }

    fn delete(&self, id: u64) -> Result<(), ApiError> {
        let mut inner = lock(&self.inner);
        inner.log.push(RecordedRequest::Delete { id });
        Self::next(&mut inner.delete, "delete")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripted_responses_are_consumed_in_order() {
        let fake = FakeApi::new();
        fake.push_get(Ok(Note::new(1, "A", "", false)));
        fake.push_get(Err(ApiError::Status(404)));
        assert_eq!(fake.get(1).expect("first").id, 1);
        assert_eq!(fake.get(1), Err(ApiError::Status(404)));
    }

    #[test]
    fn calls_are_recorded_in_order() {
        let fake = FakeApi::new();
        fake.push_list(Ok(Page::new(vec![], 1, 20, 0)));
        fake.push_delete(Ok(()));
        let _ = fake.list("x", 3);
        let _ = fake.delete(7);
        assert_eq!(
            fake.requests(),
            vec![
                RecordedRequest::List {
                    query: String::from("x"),
                    page: 3
                },
                RecordedRequest::Delete { id: 7 },
            ]
        );
    }

    #[test]
    fn clones_share_the_scripts() {
        let fake = FakeApi::new();
        let clone = fake.clone();
        clone.push_get(Ok(Note::new(5, "A", "", false)));
        assert_eq!(fake.get(5).expect("shared script").id, 5);
        assert_eq!(clone.requests().len(), 1);
    }

    #[test]
    #[should_panic(expected = "no scripted response")]
    fn missing_scripts_panic_with_a_clear_message() {
        let fake = FakeApi::new();
        let _ = fake.get(1);
    }
}
