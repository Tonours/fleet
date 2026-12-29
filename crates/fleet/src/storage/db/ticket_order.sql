-- The request, by its digest, of the order that the last start of a ticket asked for.
ALTER TABLE tickets ADD COLUMN order_request TEXT;
