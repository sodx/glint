//! What Glint knows about the machine and the projects on it: which test runner, framework or
//! editor a project uses (`detect`), php-fpm pools (`fpm`) and programs that started before
//! Glint was set up (`stale`). Language and framework names live here, not in `glint-core`
//! (CLAUDE.md invariant 2).

pub mod detect;
pub mod fpm;
pub mod stale;
