CREATE TABLE collection_reviews (
    owner_id        TEXT PRIMARY KEY,
    has_new_scripts INTEGER NOT NULL,
    new_hosts       TEXT NOT NULL
);
CREATE TRIGGER collection_reviews_end_with_their_collection
AFTER DELETE ON collections
BEGIN
    DELETE FROM collection_reviews WHERE owner_id = OLD.id;
END;
