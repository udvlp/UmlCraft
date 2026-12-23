PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
-- What SQLite reads and other databases do not, in the form its `.dump` writes (written by
-- hand; the CI job "SQL on real servers" loads it into SQLite as it is).
CREATE TABLE IF NOT EXISTS "Customer" (
	"Id"	INTEGER NOT NULL,
	"Name"	TEXT NOT NULL COLLATE NOCASE,
	[E-Mail]	NVARCHAR(120) UNIQUE,
	`active`	BOOLEAN NOT NULL DEFAULT 1 CHECK ("active" IN (0, 1)),
	"kind"	TEXT NOT NULL DEFAULT "private" CHECK (kind IN ("private", 'company')),
	"balance"	NUMERIC DEFAULT 0.0,
	"score"	REAL,
	"photo"	BLOB DEFAULT x'00ff',
	"path"	VARCHAR(40) DEFAULT 'C:\temp',
	"created_at"	DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
	"changed_at"	TEXT DEFAULT (datetime('now')),
	"token"	TEXT DEFAULT (lower(hex(randomblob(16)))),
	PRIMARY KEY("Id" AUTOINCREMENT)
);
INSERT INTO Customer VALUES(1,'O''Neil; x','a@example.org',1,'private',0,1.5,NULL,'C:\temp','2026-01-01','2026-01-01','t');
CREATE TABLE product (
  id INTEGER PRIMARY KEY, -- counts itself
  code TEXT NOT NULL CHECK (length(code) >= 3),
  price DECIMAL(8, 2) NOT NULL CHECK (Price > 0),
  gross GENERATED ALWAYS AS (price * 1.19) VIRTUAL,
  anything,
  kindOfThing FLOATING POINT,
  weird THING,
  CHECK (typeof(price) <> 'text')
);
CREATE TABLE "order" (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  customer INTEGER NOT NULL REFERENCES customer ON DELETE CASCADE ON UPDATE NO ACTION,
  "group" INT DEFAULT -1,
  ordered DATE DEFAULT CURRENT_DATE,
  UNIQUE (customer, ordered) ON CONFLICT IGNORE
);
CREATE TABLE order_line (
  order_id INTEGER NOT NULL,
  product_id INTEGER NOT NULL,
  quantity UNSIGNED BIG INT NOT NULL DEFAULT (1),
  PRIMARY KEY (order_id, product_id),
  FOREIGN KEY (order_id) REFERENCES "order" (id) ON DELETE CASCADE,
  CONSTRAINT fk_product FOREIGN KEY (product_id) REFERENCES product (id) DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;
CREATE TABLE customer_note (
  customer_id INTEGER PRIMARY KEY REFERENCES "Customer" (id),
  note TEXT
) STRICT;
CREATE VIRTUAL TABLE search USING fts5(name, note);
CREATE TABLE IF NOT EXISTS 'search_data'(id INTEGER PRIMARY KEY, block BLOB);
CREATE TABLE IF NOT EXISTS 'search_idx'(segid, term, pgno, PRIMARY KEY(segid, term)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS 'search_content'(id INTEGER PRIMARY KEY, c0, c1);
CREATE TABLE IF NOT EXISTS 'search_docsize'(id INTEGER PRIMARY KEY, sz BLOB);
CREATE TABLE IF NOT EXISTS 'search_config'(k PRIMARY KEY, v) WITHOUT ROWID;
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence VALUES('Customer',1);
CREATE INDEX ix_order_group ON "order" ("group" DESC);
CREATE UNIQUE INDEX uq_product_code ON product (code COLLATE NOCASE);
CREATE INDEX ix_product_lower ON product (lower(code));
CREATE TRIGGER touch AFTER UPDATE ON "Customer" BEGIN
  UPDATE "Customer" SET changed_at = CASE WHEN 1 THEN datetime('now') END;
  SELECT 'END;';
END;
CREATE VIEW active_customer AS SELECT Id, Name FROM Customer WHERE active;
COMMIT;
