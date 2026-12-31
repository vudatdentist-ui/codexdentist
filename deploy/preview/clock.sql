-- Moves the invented clinic day to today and to this hour. 10:50 in the story is "now", kept inside working hours.
CREATE SCHEMA IF NOT EXISTS preview;
CREATE TABLE IF NOT EXISTS preview.clock (anchor timestamp NOT NULL);
INSERT INTO preview.clock SELECT timestamp '2026-12-31 10:50' WHERE NOT EXISTS (SELECT 1 FROM preview.clock);
DO $$
DECLARE here timestamp := now() AT TIME ZONE 'Asia/Ho_Chi_Minh'; was timestamp; want timestamp; step interval;
BEGIN
  SELECT anchor INTO was FROM preview.clock;
  want := date_trunc('day', here) + make_interval(mins => LEAST(1200, GREATEST(480, (floor(extract(epoch FROM here - date_trunc('day', here)) / 900) * 15)::int)) + 5);
  step := want - was;
  IF step <> interval '0' THEN
    UPDATE "Appointment" SET "startsAt" = "startsAt" + step, "endsAt" = "endsAt" + step;
    UPDATE preview.clock SET anchor = want;
  END IF;
END $$;
