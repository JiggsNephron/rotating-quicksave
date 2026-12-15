# Validation — 0.1.7, 2026-12-15

Test machine: Windows x64, Rust 1.100.1, MSVC 14.44.35207, Windows SDK 10.0.26100.0.
Rust compiler, Cargo and standard library were downloaded from the official Rust
distribution and verified against its SHA-256 manifest, into an isolated workspace.
No global toolchain installation or Cargo dependencies.

Twenty-four tests passed, including:

* configuration validation, custom keys and slot lists;
* oldest-owned replacement while skipping protected user slots;
* refusal of staged/corrupt saves and recognition of a newly committed version;
* atomic ownership persistence and root binding;
* detection of changed save fingerprints;
* refusal of ambiguous save providers;
* original-wrapper passthrough, own-request redirection, and cancellation on a manual save;
* zero-filled empty game records, occupied records with the same zero at +0xC4,
  unreadable metadata and the combined empty/owned/manual-save eligibility rules;
* read-only inspection of the user's existing Vodka save provider;
* supported game image identity and save function byte validation;
* native handler scanning and mission flag resolution on the supplied game image.

The image tests mapped the original PE as a resource without executing its code.
The provider test only read saves. No game saves were changed.

## Reproduced startup failure and fix

The user's diagnostics reported STATUS_STACK_OVERFLOW (0xC00000FD), at
quicksave_ring.dll+0x39f17, called from DllMain+0x16, during DLL_THREAD_ATTACH
(rdx=2). Disassembly of 0.1.0 confirmed a 0x10138-byte (65,848-byte) stack
allocation BEFORE checking the notification reason. It came from an inlined
32,768-element UTF-16 filename buffer. Thus even a thread notification that
performed no initialization could overflow a small game-thread stack.

The old DLL was loaded in a separate test process with an intentionally invalid
INI, preventing save discovery, image scanning and hooks. Creating a 64 KiB thread
reproduced the exact exit code -1073741571 (0xC00000FD).

The replacement uses a heap filename buffer and starts a dedicated 4 MiB worker
using CreateThread. It does not call DisableThreadLibraryCalls with the static CRT.
The compiled DllMain consists of a reason check, a branch to startup on process
attach, and return true otherwise; the notification path allocates no stack frame.

Two real loader tests passed with the replacement DLL:

* 32 Windows DLL thread attach/detach notification pairs on 64 KiB stacks.
* LoadLibrary itself called on a 64 KiB stack.

The test host source is included in tools/loader_smoke.rs. All 11 existing tests
also passed with the startup correction. The loader tests execute the DLL but
deliberately stop its worker at config validation. They do not execute game code.

## Empty-slot correction in 0.1.2

The 0.1.1 log showed slots 11–15 protected before any save request. Read-only
inspection found no disk containers for these slots and an empty ownership file.
A read of the running title's 16 slot records showed that slots 6–15 were wholly
zeroed. Slots 1–5 and the vanilla autosave slot 16 had populated records matching
the occupied slots on disk. The byte at +0xC4 was ZERO in both empty and occupied
records. The inherited +0x8C filename annotation was also incorrect: occupied
records held display/date text there, not SARC container names.

0.1.2 treats a zeroed full record as empty only when the disk container is absent
and no manual write was observed. Nonzero/unreadable records remain protected
when the container is absent. Existing containers still require matching mod
ownership. Two new regression tests cover these cases, bringing the suite to 13.
Live process inspection used only OpenProcess(PROCESS_VM_READ) and
ReadProcessMemory on the known slot array; no game memory was modified.

The **replacement** has not been installed or run in the live game. Hook execution, hotkey
handling, save request acceptance, rotation under gameplay, save/load behavior,
and coexistence with other mods remain unverified. A disk commit is not a
guarantee that a save is loadable. Back up the full title data directory first.

## Custom chime in 0.1.3

Only success notification audio changed: a bundled 0.38-second, mono 44.1 kHz
16-bit PCM synthesized chime replaces MessageBeep. PlaySound uses FILENAME,
ASYNC, NODEFAULT and NOSTOP. Missing/invalid audio is logged without changing
save success or playing the system alert. The existing sound-off setting remains.
The generator is included as tools/make_chime.ps1. The WAV header and payload
length were checked, and both loader regressions plus all 13 existing tests passed.

## Manual overwrites and numbered titles in 0.1.4

Five new tests bring the suite to 18. They cover default compatibility with older
INIs; custom-name validation; an owned slot manually overwritten and immediately
exited before worker reconciliation; ownership persistence across restart; refusal
to adopt a pre-existing unowned save; temporary staged writes preserving the old
reservation; legacy strict policy; bounded/idempotent UTF-8 title prefixes; and
execution of the actual formatter trampoline against a synthetic native function
with the verified game prologue. The native test checks the returned pointer,
numbered output, repeated calls, and no prefix on an unowned slot.

The formatter's first 15 bytes are checked before installing its patch. The
trampoline preserves the first five complete push instructions, resumes at the
original sub instruction, and only prefixes a pointer matching the known
128-byte title buffer in the slot array. No save containers are renamed or edited.
Manual overwrites of existing owned slots remain in the rotation and update
recency, including after an immediate game exit. Unknown disk saves remain
protected. With recycling enabled, ownership is a slot reservation, so external
replacements of already-owned saves also remain recyclable. Strict policy is
available through recycle_manual_overwrites=off.

The replacement has not been installed or tested in the live game. The existing
0.1.2 save commit was confirmed by the user's log. Actual menu labels and manual
overwrite behavior in 0.1.4 still require an in-game check. No real saves were
written by the development tests.

## Automatic pool and explicit takeover in 0.1.5

Five new tests bring the suite to 23. They cover default count/protection settings,
legacy fixed-range compatibility, explicit count precedence, invalid counts,
fresh selection of physical slots 11–15, root-bound pool persistence, unchanged
pool membership across restarts, stable labels on growth/shrink, unused slots
before occupied saves, migration of already-owned slots, protection refusing a
fully occupied game, and takeover selecting exactly 5/8/9/10/11 when those are
the oldest. Adoption is restricted to the chosen pool and ranks the first
replacement by actual commit time. An unchanged pool is not repeatedly re-ranked.
The save observer also checks that takeover applies only inside the chosen pool.

Both small-stack loader regressions passed with the replacement. No real
existing saves were adopted or overwritten by development tools. The new
automatic/takeover behavior has not been exercised in the live game.

## Highest empty slot in 0.1.6

The existing rotation regression now includes an unordered pool and checks that
the highest-numbered EMPTY physical slot is selected without changing the pool
order; higher protected/occupied slots are skipped. Existing assertions continue
to verify oldest-owned replacement when no empty slots remain. No pool/state
schema or naming code changed. All 23 tests and both small-stack loader checks
passed. The new fill order has not been exercised in the live game.

## Highest-first automatic labels in 0.1.7

A new regression verifies the exact 15→1, 14→2, 13→3, 12→4, 11→5 mapping,
descending numeric rank for an unordered/non-contiguous pool, unchanged original
pool order and unchanged assignments for explicit custom labels. The existing
native formatter test now expects physical slot 11 to display label 5 and still
checks pointer preservation, idempotence and exclusion of unowned slots.
All 24 tests and both small-stack loader checks passed. This release changes
only generated menu prefixes; no state/pool migration or save file writes occur.
The new labels have not been checked in the live game's menu.
