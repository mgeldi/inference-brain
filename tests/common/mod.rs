//! The std-only fixtures of `src/testkit`, shared by the integration tests, so they use the same
//! temporary directories, waits and loopback server as the unit tests.

// why: each test crate uses only some of these helpers, and the others are dead code there
#[expect(dead_code, reason = "each test crate uses a subset of this fixture")]
#[path = "../../src/testkit/tempdir.rs"]
pub(crate) mod tempdir;

// why: as above
#[expect(dead_code, reason = "each test crate uses a subset of this fixture")]
#[path = "../../src/testkit/wait.rs"]
pub(crate) mod wait;

// why: as above
#[expect(dead_code, reason = "each test crate uses a subset of this fixture")]
#[path = "../../src/testkit/http.rs"]
pub(crate) mod http;
