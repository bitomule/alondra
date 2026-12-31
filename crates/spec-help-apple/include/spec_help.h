// implements: spec-help
#ifndef ALONDRA_SPEC_HELP_H
#define ALONDRA_SPEC_HELP_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#pragma clang assume_nonnull begin

/// A project whose specs were checked. It never changes, so any thread may ask it.
typedef struct AlondraSpecHelpProject AlondraSpecHelpProject;

/// An answer in JSON, to be given back with `alondra_spec_help_free`. `bytes` is null when Probata
/// failed.
typedef struct {
    uint8_t *_Nullable bytes;
    size_t length;
} AlondraSpecHelpAnswer;

/// Checks the files of a request in JSON, or gives null when Probata failed. To be given back with
/// `alondra_spec_help_close`.
AlondraSpecHelpProject *_Nullable alondra_spec_help_check(const uint8_t *request, size_t length);

/// A check that fails inside, for the tests.
AlondraSpecHelpProject *_Nullable alondra_spec_help_failing_check(void);

/// Whether a file, its path in JSON, declares something: one that cannot be read does not.
bool alondra_spec_help_knows(const AlondraSpecHelpProject *project, const uint8_t *path, size_t length);

AlondraSpecHelpAnswer alondra_spec_help_problems(const AlondraSpecHelpProject *project);
AlondraSpecHelpAnswer alondra_spec_help_elements(const AlondraSpecHelpProject *project);
AlondraSpecHelpAnswer alondra_spec_help_offers(const AlondraSpecHelpProject *project, const uint8_t *request, size_t length);
AlondraSpecHelpAnswer alondra_spec_help_name(const AlondraSpecHelpProject *project, const uint8_t *request, size_t length);
AlondraSpecHelpAnswer alondra_spec_help_version(void);

void alondra_spec_help_free(AlondraSpecHelpAnswer answer);
void alondra_spec_help_close(AlondraSpecHelpProject *project);

/// How many checked projects have not been closed.
size_t alondra_spec_help_open_projects(void);

#pragma clang assume_nonnull end

#endif
