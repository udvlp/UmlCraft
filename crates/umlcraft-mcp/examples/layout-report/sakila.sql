-- A schema in the style of MySQL's Sakila sample database (a DVD rental chain), with a few
-- tables more (suppliers, purchase orders, reviews, promotions, loyalty), 24 tables in all:
-- the SQL corpus of the layout report. Written for it, not a dump of the real database.

CREATE TABLE country (
    country_id   SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    country      VARCHAR(50) NOT NULL,
    last_update  TIMESTAMP NOT NULL,
    PRIMARY KEY (country_id)
) ENGINE=InnoDB;

CREATE TABLE city (
    city_id      SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    city         VARCHAR(50) NOT NULL,
    country_id   SMALLINT UNSIGNED NOT NULL,
    last_update  TIMESTAMP NOT NULL,
    PRIMARY KEY (city_id),
    CONSTRAINT fk_city_country FOREIGN KEY (country_id) REFERENCES country (country_id)
) ENGINE=InnoDB;

CREATE TABLE address (
    address_id   SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    address      VARCHAR(50) NOT NULL,
    district     VARCHAR(20) NOT NULL,
    city_id      SMALLINT UNSIGNED NOT NULL,
    postal_code  VARCHAR(10),
    phone        VARCHAR(20) NOT NULL,
    PRIMARY KEY (address_id),
    CONSTRAINT fk_address_city FOREIGN KEY (city_id) REFERENCES city (city_id)
) ENGINE=InnoDB;

CREATE TABLE language (
    language_id  TINYINT UNSIGNED NOT NULL AUTO_INCREMENT,
    name         CHAR(20) NOT NULL,
    PRIMARY KEY (language_id)
) ENGINE=InnoDB;

CREATE TABLE category (
    category_id  TINYINT UNSIGNED NOT NULL AUTO_INCREMENT,
    name         VARCHAR(25) NOT NULL,
    PRIMARY KEY (category_id)
) ENGINE=InnoDB;

CREATE TABLE actor (
    actor_id     SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    first_name   VARCHAR(45) NOT NULL,
    last_name    VARCHAR(45) NOT NULL,
    PRIMARY KEY (actor_id)
) ENGINE=InnoDB;

CREATE TABLE film (
    film_id              SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    title                VARCHAR(128) NOT NULL,
    description          TEXT,
    release_year         YEAR,
    language_id          TINYINT UNSIGNED NOT NULL,
    original_language_id TINYINT UNSIGNED,
    rental_duration      TINYINT UNSIGNED NOT NULL,
    rental_rate          DECIMAL(4,2) NOT NULL,
    length               SMALLINT UNSIGNED,
    rating               VARCHAR(5),
    PRIMARY KEY (film_id),
    CONSTRAINT fk_film_language FOREIGN KEY (language_id) REFERENCES language (language_id),
    CONSTRAINT fk_film_language_original FOREIGN KEY (original_language_id)
        REFERENCES language (language_id)
) ENGINE=InnoDB;

CREATE TABLE film_actor (
    actor_id     SMALLINT UNSIGNED NOT NULL,
    film_id      SMALLINT UNSIGNED NOT NULL,
    PRIMARY KEY (actor_id, film_id),
    CONSTRAINT fk_film_actor_actor FOREIGN KEY (actor_id) REFERENCES actor (actor_id),
    CONSTRAINT fk_film_actor_film FOREIGN KEY (film_id) REFERENCES film (film_id)
) ENGINE=InnoDB;

CREATE TABLE film_category (
    film_id      SMALLINT UNSIGNED NOT NULL,
    category_id  TINYINT UNSIGNED NOT NULL,
    PRIMARY KEY (film_id, category_id),
    CONSTRAINT fk_film_category_film FOREIGN KEY (film_id) REFERENCES film (film_id),
    CONSTRAINT fk_film_category_category FOREIGN KEY (category_id)
        REFERENCES category (category_id)
) ENGINE=InnoDB;

CREATE TABLE store (
    store_id          TINYINT UNSIGNED NOT NULL AUTO_INCREMENT,
    manager_staff_id  TINYINT UNSIGNED NOT NULL,
    address_id        SMALLINT UNSIGNED NOT NULL,
    PRIMARY KEY (store_id),
    UNIQUE KEY idx_unique_manager (manager_staff_id),
    CONSTRAINT fk_store_address FOREIGN KEY (address_id) REFERENCES address (address_id)
) ENGINE=InnoDB;

CREATE TABLE staff (
    staff_id     TINYINT UNSIGNED NOT NULL AUTO_INCREMENT,
    first_name   VARCHAR(45) NOT NULL,
    last_name    VARCHAR(45) NOT NULL,
    address_id   SMALLINT UNSIGNED NOT NULL,
    email        VARCHAR(50),
    store_id     TINYINT UNSIGNED NOT NULL,
    username     VARCHAR(16) NOT NULL,
    PRIMARY KEY (staff_id),
    CONSTRAINT fk_staff_address FOREIGN KEY (address_id) REFERENCES address (address_id),
    CONSTRAINT fk_staff_store FOREIGN KEY (store_id) REFERENCES store (store_id)
) ENGINE=InnoDB;

ALTER TABLE store ADD CONSTRAINT fk_store_staff FOREIGN KEY (manager_staff_id)
    REFERENCES staff (staff_id);

CREATE TABLE membership_tier (
    tier_id      TINYINT UNSIGNED NOT NULL AUTO_INCREMENT,
    name         VARCHAR(20) NOT NULL,
    discount     DECIMAL(4,2) NOT NULL,
    PRIMARY KEY (tier_id)
) ENGINE=InnoDB;

CREATE TABLE customer (
    customer_id  SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    store_id     TINYINT UNSIGNED NOT NULL,
    first_name   VARCHAR(45) NOT NULL,
    last_name    VARCHAR(45) NOT NULL,
    email        VARCHAR(50),
    address_id   SMALLINT UNSIGNED NOT NULL,
    active       BOOLEAN NOT NULL,
    create_date  DATETIME NOT NULL,
    PRIMARY KEY (customer_id),
    CONSTRAINT fk_customer_store FOREIGN KEY (store_id) REFERENCES store (store_id),
    CONSTRAINT fk_customer_address FOREIGN KEY (address_id) REFERENCES address (address_id)
) ENGINE=InnoDB;

CREATE TABLE loyalty_account (
    customer_id  SMALLINT UNSIGNED NOT NULL,
    tier_id      TINYINT UNSIGNED NOT NULL,
    points       INT UNSIGNED NOT NULL,
    since        DATE NOT NULL,
    PRIMARY KEY (customer_id),
    CONSTRAINT fk_loyalty_customer FOREIGN KEY (customer_id) REFERENCES customer (customer_id),
    CONSTRAINT fk_loyalty_tier FOREIGN KEY (tier_id) REFERENCES membership_tier (tier_id)
) ENGINE=InnoDB;

CREATE TABLE inventory (
    inventory_id  MEDIUMINT UNSIGNED NOT NULL AUTO_INCREMENT,
    film_id       SMALLINT UNSIGNED NOT NULL,
    store_id      TINYINT UNSIGNED NOT NULL,
    PRIMARY KEY (inventory_id),
    CONSTRAINT fk_inventory_film FOREIGN KEY (film_id) REFERENCES film (film_id),
    CONSTRAINT fk_inventory_store FOREIGN KEY (store_id) REFERENCES store (store_id)
) ENGINE=InnoDB;

CREATE TABLE rental (
    rental_id     INT NOT NULL AUTO_INCREMENT,
    rental_date   DATETIME NOT NULL,
    inventory_id  MEDIUMINT UNSIGNED NOT NULL,
    customer_id   SMALLINT UNSIGNED NOT NULL,
    return_date   DATETIME,
    staff_id      TINYINT UNSIGNED NOT NULL,
    PRIMARY KEY (rental_id),
    CONSTRAINT fk_rental_inventory FOREIGN KEY (inventory_id)
        REFERENCES inventory (inventory_id),
    CONSTRAINT fk_rental_customer FOREIGN KEY (customer_id) REFERENCES customer (customer_id),
    CONSTRAINT fk_rental_staff FOREIGN KEY (staff_id) REFERENCES staff (staff_id)
) ENGINE=InnoDB;

CREATE TABLE payment (
    payment_id    SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    customer_id   SMALLINT UNSIGNED NOT NULL,
    staff_id      TINYINT UNSIGNED NOT NULL,
    rental_id     INT,
    amount        DECIMAL(5,2) NOT NULL,
    payment_date  DATETIME NOT NULL,
    PRIMARY KEY (payment_id),
    CONSTRAINT fk_payment_customer FOREIGN KEY (customer_id) REFERENCES customer (customer_id),
    CONSTRAINT fk_payment_staff FOREIGN KEY (staff_id) REFERENCES staff (staff_id),
    CONSTRAINT fk_payment_rental FOREIGN KEY (rental_id) REFERENCES rental (rental_id)
) ENGINE=InnoDB;

CREATE TABLE review (
    review_id    INT NOT NULL AUTO_INCREMENT,
    film_id      SMALLINT UNSIGNED NOT NULL,
    customer_id  SMALLINT UNSIGNED NOT NULL,
    stars        TINYINT UNSIGNED NOT NULL,
    body         TEXT,
    PRIMARY KEY (review_id),
    CONSTRAINT fk_review_film FOREIGN KEY (film_id) REFERENCES film (film_id),
    CONSTRAINT fk_review_customer FOREIGN KEY (customer_id) REFERENCES customer (customer_id)
) ENGINE=InnoDB;

CREATE TABLE promotion (
    promotion_id  SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    name          VARCHAR(60) NOT NULL,
    starts        DATE NOT NULL,
    ends          DATE NOT NULL,
    store_id      TINYINT UNSIGNED,
    PRIMARY KEY (promotion_id),
    CONSTRAINT fk_promotion_store FOREIGN KEY (store_id) REFERENCES store (store_id)
) ENGINE=InnoDB;

CREATE TABLE promotion_film (
    promotion_id  SMALLINT UNSIGNED NOT NULL,
    film_id       SMALLINT UNSIGNED NOT NULL,
    PRIMARY KEY (promotion_id, film_id),
    CONSTRAINT fk_promotion_film_promotion FOREIGN KEY (promotion_id)
        REFERENCES promotion (promotion_id),
    CONSTRAINT fk_promotion_film_film FOREIGN KEY (film_id) REFERENCES film (film_id)
) ENGINE=InnoDB;

CREATE TABLE supplier (
    supplier_id  SMALLINT UNSIGNED NOT NULL AUTO_INCREMENT,
    name         VARCHAR(80) NOT NULL,
    address_id   SMALLINT UNSIGNED NOT NULL,
    PRIMARY KEY (supplier_id),
    CONSTRAINT fk_supplier_address FOREIGN KEY (address_id) REFERENCES address (address_id)
) ENGINE=InnoDB;

CREATE TABLE purchase_order (
    order_id     INT NOT NULL AUTO_INCREMENT,
    supplier_id  SMALLINT UNSIGNED NOT NULL,
    store_id     TINYINT UNSIGNED NOT NULL,
    staff_id     TINYINT UNSIGNED NOT NULL,
    ordered      DATE NOT NULL,
    PRIMARY KEY (order_id),
    CONSTRAINT fk_order_supplier FOREIGN KEY (supplier_id) REFERENCES supplier (supplier_id),
    CONSTRAINT fk_order_store FOREIGN KEY (store_id) REFERENCES store (store_id),
    CONSTRAINT fk_order_staff FOREIGN KEY (staff_id) REFERENCES staff (staff_id)
) ENGINE=InnoDB;

CREATE TABLE purchase_order_line (
    order_id     INT NOT NULL,
    line_no      SMALLINT UNSIGNED NOT NULL,
    film_id      SMALLINT UNSIGNED NOT NULL,
    quantity     SMALLINT UNSIGNED NOT NULL,
    unit_price   DECIMAL(6,2) NOT NULL,
    PRIMARY KEY (order_id, line_no),
    CONSTRAINT fk_order_line_order FOREIGN KEY (order_id) REFERENCES purchase_order (order_id),
    CONSTRAINT fk_order_line_film FOREIGN KEY (film_id) REFERENCES film (film_id)
) ENGINE=InnoDB;
