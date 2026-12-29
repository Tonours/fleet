-- The PR of an order as Fleet last read it.
ALTER TABLE factory_orders ADD COLUMN seen TEXT CHECK (seen IS NULL OR json_valid(seen));
