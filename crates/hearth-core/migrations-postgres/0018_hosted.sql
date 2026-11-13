-- Generated from migrations/0018_hosted.sql by db::postgres::translate. Do not edit.
-- Hosted mode: each household's student sign-in page is reached with its own code, so a
-- shared server never lists one family's children to another.
ALTER TABLE household ADD COLUMN signin_code TEXT;
CREATE UNIQUE INDEX household_signin_code ON household(signin_code);
