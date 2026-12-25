-- Message content used to be HTML-escaped before it was stored. It is now stored
-- as typed, so undo one layer of escaping in existing rows.
-- `&amp;` has to be replaced last: replacing it first would turn `&amp;lt;` (a
-- typed `&lt;`) into `<`.
-- Messages that were edited may carry further layers. Those cannot be told apart
-- from text that really contains entities, so they are left alone.
-- Compatible with SQLite + PostgreSQL.

UPDATE messages
SET content = REPLACE(REPLACE(REPLACE(REPLACE(REPLACE(content, '&#39;', ''''), '&quot;', '"'), '&gt;', '>'), '&lt;', '<'), '&amp;', '&')
WHERE content LIKE '%&%';

UPDATE dm_messages
SET content = REPLACE(REPLACE(REPLACE(REPLACE(REPLACE(content, '&#39;', ''''), '&quot;', '"'), '&gt;', '>'), '&lt;', '<'), '&amp;', '&')
WHERE content LIKE '%&%';
