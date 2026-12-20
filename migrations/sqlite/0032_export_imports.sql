-- Imports of imgstow's own full exports (IMP-04, ADR 0053): the manifest the
-- plan was checked against, so that exactly that export's organisation is
-- applied after the copy, and the name of the exported library.
ALTER TABLE imports ADD COLUMN export_manifest TEXT;
ALTER TABLE imports ADD COLUMN export_library TEXT;
