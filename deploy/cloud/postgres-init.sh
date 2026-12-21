#!/bin/sh
# Runs once, when the PostgreSQL volume is new: the operator role may create
# a database and a role per tenant, and is not a superuser (ADR 0064).
set -eu
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname postgres \
    -v password="$IMGSTOW_OPERATOR_PASSWORD" <<'SQL'
CREATE ROLE imgstow_operator LOGIN CREATEDB CREATEROLE PASSWORD :'password';
CREATE DATABASE imgstow_operator OWNER imgstow_operator
    TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C';
REVOKE ALL ON DATABASE imgstow_operator FROM PUBLIC;
SQL
