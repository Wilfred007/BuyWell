-- D20 Nigeria region reference data.
--
-- Provisional source of truth: the legacy nigeria_regions_data.json snapshot
-- committed in ce08ef1f, fetched from naija-places.toneflix.com.ng at
-- 2025-11-22T23:02:08.522408+00:00. SHA-256:
-- ec8d5999fde412f9f560ccfbc08e495a89acceef82c2e0ffa5a0f8ddb1c79de1.
--
-- The raw payload is retained verbatim below. Its collector used BA for both
-- Bauchi and the South-South slot intended for Bayelsa, so Bauchi occurs twice
-- and Bayelsa does not occur. The legacy loader used ON CONFLICT upserts; the
-- normalized seed deliberately reproduces that effective result (the later BA
-- record wins) instead of silently substituting a different dataset. The owner
-- source/version decision remains open.

SET lock_timeout = '3s';
SET statement_timeout = '30s';

CREATE TABLE geo_reference_datasets (
    version TEXT PRIMARY KEY,
    source_name TEXT NOT NULL,
    source_commit TEXT NOT NULL,
    fetched_at TIMESTAMPTZ NOT NULL,
    sha256 CHAR(64) NOT NULL UNIQUE,
    payload JSONB NOT NULL
);

COMMENT ON TABLE geo_reference_datasets IS
    'Versioned raw geo snapshots; D20 starts with the legacy ce08ef1f payload pending an owner source decision.';

CREATE TABLE geo_regions (
    id SMALLINT PRIMARY KEY,
    name VARCHAR(100) NOT NULL UNIQUE,
    code VARCHAR(20) NOT NULL UNIQUE,
    dataset_version TEXT NOT NULL REFERENCES geo_reference_datasets(version) ON DELETE RESTRICT
);

CREATE TABLE geo_states (
    id INTEGER PRIMARY KEY,
    region_id SMALLINT NOT NULL REFERENCES geo_regions(id) ON DELETE RESTRICT,
    name VARCHAR(100) NOT NULL,
    iso2 CHAR(2) NOT NULL UNIQUE,
    country_code CHAR(2) NOT NULL,
    latitude NUMERIC(10, 8),
    longitude NUMERIC(11, 8),
    dataset_version TEXT NOT NULL REFERENCES geo_reference_datasets(version) ON DELETE RESTRICT
);

CREATE TABLE geo_lgas (
    id INTEGER PRIMARY KEY,
    state_id INTEGER NOT NULL REFERENCES geo_states(id) ON DELETE RESTRICT,
    name VARCHAR(100) NOT NULL,
    slug VARCHAR(100),
    code VARCHAR(20),
    state_name VARCHAR(100),
    dataset_version TEXT NOT NULL REFERENCES geo_reference_datasets(version) ON DELETE RESTRICT,
    CONSTRAINT geo_lgas_state_name_unique UNIQUE (state_id, name)
);

CREATE TABLE geo_cities (
    id INTEGER PRIMARY KEY,
    lga_id INTEGER REFERENCES geo_lgas(id) ON DELETE RESTRICT,
    state_id INTEGER NOT NULL REFERENCES geo_states(id) ON DELETE RESTRICT,
    name VARCHAR(100) NOT NULL,
    latitude NUMERIC(10, 8),
    longitude NUMERIC(11, 8),
    dataset_version TEXT NOT NULL REFERENCES geo_reference_datasets(version) ON DELETE RESTRICT,
    CONSTRAINT geo_cities_state_name_unique UNIQUE (state_id, name)
);

INSERT INTO geo_reference_datasets (
    version, source_name, source_commit, fetched_at, sha256, payload
)
VALUES (
    'legacy-ce08ef1f-2025-11-22',
    'legacy nigeria_regions_data.json (Naija Places/Toneflix fetch)',
    'ce08ef1f',
    '2025-11-22T23:02:08.522408+00:00',
    'ec8d5999fde412f9f560ccfbc08e495a89acceef82c2e0ffa5a0f8ddb1c79de1',
    $geo$
{
  "regions": [
    {
      "name": "North Central",
      "code": "NORTH_CENTRAL",
      "states": [
        {
          "id": 293,
          "name": "Abuja Federal Capital Territory",
          "iso2": "FC",
          "country_code": "NG",
          "latitude": 8.8940691,
          "longitude": 7.1860402,
          "lgas": [
            {
              "id": 268,
              "slug": "abaji",
              "name": "Abaji",
              "code": "ABJ",
              "state": "FCT",
              "state_id": 15,
              "cities": []
            },
            {
              "id": 269,
              "slug": "abuja-municipal",
              "name": "Abuja Municipal",
              "code": "ABC",
              "state": "FCT",
              "state_id": 15,
              "cities": []
            },
            {
              "id": 270,
              "slug": "bwari",
              "name": "Bwari",
              "code": "BWR",
              "state": "FCT",
              "state_id": 15,
              "cities": []
            },
            {
              "id": 271,
              "slug": "gwagwalada",
              "name": "Gwagwalada",
              "code": "GWA",
              "state": "FCT",
              "state_id": 15,
              "cities": []
            },
            {
              "id": 272,
              "slug": "kuje",
              "name": "Kuje",
              "code": "KUJ",
              "state": "FCT",
              "state_id": 15,
              "cities": []
            },
            {
              "id": 273,
              "slug": "kwali",
              "name": "Kwali",
              "code": "KWL",
              "state": "FCT",
              "state_id": 15,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76749,
              "name": "Abuja",
              "latitude": 9.05785,
              "longitude": 7.49508,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 76990,
              "name": "Kuje",
              "latitude": 8.87952,
              "longitude": 7.22756,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 76997,
              "name": "Kwali",
              "latitude": 8.88346,
              "longitude": 7.01858,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 77014,
              "name": "Madala",
              "latitude": 9.10444,
              "longitude": 7.21333,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153362,
              "name": "Bamburu",
              "latitude": 9.1136,
              "longitude": 7.1096,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153363,
              "name": "Gwarinpa",
              "latitude": 9.1099,
              "longitude": 7.4042,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153364,
              "name": "Gwagwalada",
              "latitude": 8.9508,
              "longitude": 7.0767,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153365,
              "name": "Maitama",
              "latitude": 9.0882,
              "longitude": 7.4934,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153366,
              "name": "Garki",
              "latitude": 9.0319,
              "longitude": 7.4828,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153367,
              "name": "Asokoro",
              "latitude": 9.0479,
              "longitude": 7.5155,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153368,
              "name": "Karu",
              "latitude": 8.9928,
              "longitude": 7.5725,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153369,
              "name": "Kubwa",
              "latitude": 9.1538,
              "longitude": 7.322,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153370,
              "name": "Kurunduma",
              "latitude": 9.0151,
              "longitude": 7.5349,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153371,
              "name": "Jikwoyi",
              "latitude": 8.9913,
              "longitude": 7.5563,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153372,
              "name": "Zuba",
              "latitude": 9.1023,
              "longitude": 7.1952,
              "state_id": 293,
              "state_code": "FC"
            },
            {
              "id": 153373,
              "name": "Wuse",
              "latitude": 9.0747,
              "longitude": 7.476,
              "state_id": 293,
              "state_code": "FC"
            }
          ]
        },
        {
          "id": 295,
          "name": "Kwara",
          "iso2": "KW",
          "country_code": "NG",
          "latitude": 8.9668961,
          "longitude": 4.3874051,
          "lgas": [
            {
              "id": 469,
              "slug": "asa",
              "name": "Asa",
              "code": "AFN",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 470,
              "slug": "baruten",
              "name": "Baruten",
              "code": "KSB",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 471,
              "slug": "edu",
              "name": "Edu",
              "code": "LAF",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 472,
              "slug": "ekiti",
              "name": "Ekiti",
              "code": "ARP",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 473,
              "slug": "ifelodun",
              "name": "Ifelodun",
              "code": "SHA",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 474,
              "slug": "ilorin-east",
              "name": "Ilorin East",
              "code": "KEY",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 475,
              "slug": "ilorin-south",
              "name": "Ilorin South",
              "code": "FUF",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 476,
              "slug": "ilorin-west",
              "name": "Ilorin West",
              "code": "LRN",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 477,
              "slug": "irepodun",
              "name": "Irepodun",
              "code": "MUN",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 478,
              "slug": "isin",
              "name": "Isin",
              "code": "WSN",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 479,
              "slug": "kaiama",
              "name": "Kaiama",
              "code": "KMA",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 480,
              "slug": "moro",
              "name": "Moro",
              "code": "BDU",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 481,
              "slug": "offa",
              "name": "Offa",
              "code": "FFA",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 482,
              "slug": "oke-ero",
              "name": "Oke Ero",
              "code": "LFF",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            },
            {
              "id": 483,
              "slug": "oyun",
              "name": "Oyun",
              "code": "LEM",
              "state": "Kwara",
              "state_id": 24,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76760,
              "name": "Ajasse Ipo",
              "latitude": 8.23333,
              "longitude": 4.81667,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 76809,
              "name": "Bode Saadu",
              "latitude": 8.939,
              "longitude": 4.78227,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 76899,
              "name": "Gwasero",
              "latitude": 9.48333,
              "longitude": 3.5,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 76946,
              "name": "Ilorin",
              "latitude": 8.49664,
              "longitude": 4.54214,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 76958,
              "name": "Jebba",
              "latitude": 9.11972,
              "longitude": 4.8236,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 76971,
              "name": "Kaiama",
              "latitude": 9.6053,
              "longitude": 3.94101,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 77001,
              "name": "Lafiagi",
              "latitude": 8.85299,
              "longitude": 5.41641,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 77051,
              "name": "Offa",
              "latitude": 8.14911,
              "longitude": 4.72074,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 77063,
              "name": "Okuta",
              "latitude": 9.21667,
              "longitude": 3.18333,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 77065,
              "name": "Omu-Aran",
              "latitude": 8.13857,
              "longitude": 5.1026,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 77087,
              "name": "Patigi",
              "latitude": 8.72851,
              "longitude": 5.75561,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 77109,
              "name": "Suya",
              "latitude": 9.46667,
              "longitude": 3.18333,
              "state_id": 295,
              "state_code": "KW"
            },
            {
              "id": 77143,
              "name": "Yashikera",
              "latitude": 9.76667,
              "longitude": 3.4,
              "state_id": 295,
              "state_code": "KW"
            }
          ]
        },
        {
          "id": 301,
          "name": "Nasarawa",
          "iso2": "NA",
          "country_code": "NG",
          "latitude": 8.4997908,
          "longitude": 8.1996937,
          "lgas": [
            {
              "id": 502,
              "slug": "akwanga",
              "name": "Akwanga",
              "code": "AKW",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 503,
              "slug": "awe",
              "name": "Awe",
              "code": "AWE",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 504,
              "slug": "doma",
              "name": "Doma",
              "code": "DMA",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 505,
              "slug": "karu",
              "name": "Karu",
              "code": "KRV",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 506,
              "slug": "keana",
              "name": "Keana",
              "code": "KEN",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 507,
              "slug": "keffi",
              "name": "Keffi",
              "code": "KEF",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 508,
              "slug": "kokona",
              "name": "Kokona",
              "code": "GRU",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 509,
              "slug": "lafia",
              "name": "Lafia",
              "code": "LFA",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 510,
              "slug": "nasarawa",
              "name": "Nasarawa",
              "code": "NSW",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 511,
              "slug": "obi",
              "name": "Obi",
              "code": "NBB",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 512,
              "slug": "toto",
              "name": "Toto",
              "code": "NTT",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            },
            {
              "id": 513,
              "slug": "wamba",
              "name": "Wamba",
              "code": "WAM",
              "state": "Nasarawa",
              "state_id": 26,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76815,
              "name": "Buga",
              "latitude": 8.49056,
              "longitude": 7.34139,
              "state_id": 301,
              "state_code": "NA"
            },
            {
              "id": 76845,
              "name": "Doma",
              "latitude": 8.39307,
              "longitude": 8.35544,
              "state_id": 301,
              "state_code": "NA"
            },
            {
              "id": 76982,
              "name": "Keffi",
              "latitude": 8.84651,
              "longitude": 7.87354,
              "state_id": 301,
              "state_code": "NA"
            },
            {
              "id": 77000,
              "name": "Lafia",
              "latitude": 8.4939,
              "longitude": 8.51532,
              "state_id": 301,
              "state_code": "NA"
            },
            {
              "id": 77038,
              "name": "Nasarawa",
              "latitude": 8.53895,
              "longitude": 7.70821,
              "state_id": 301,
              "state_code": "NA"
            },
            {
              "id": 77132,
              "name": "Wamba",
              "latitude": 8.94153,
              "longitude": 8.60315,
              "state_id": 301,
              "state_code": "NA"
            }
          ]
        },
        {
          "id": 317,
          "name": "Niger",
          "iso2": "NI",
          "country_code": "NG",
          "latitude": 9.9309224,
          "longitude": 5.598321,
          "lgas": [
            {
              "id": 514,
              "slug": "agaie",
              "name": "Agaie",
              "code": "AGA",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 515,
              "slug": "agwara",
              "name": "Agwara",
              "code": "AGR",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 516,
              "slug": "bida",
              "name": "Bida",
              "code": "BDA",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 517,
              "slug": "borgu",
              "name": "Borgu",
              "code": "NBS",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 518,
              "slug": "bosso",
              "name": "Bosso",
              "code": "BKY",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 519,
              "slug": "chanchaga",
              "name": "Chanchaga",
              "code": "MNA",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 520,
              "slug": "gbako",
              "name": "Gbako",
              "code": "LMU",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 521,
              "slug": "gurara",
              "name": "Gurara",
              "code": "GWU",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 522,
              "slug": "katcha",
              "name": "Katcha",
              "code": "KHA",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 523,
              "slug": "kontagora",
              "name": "Kontagora",
              "code": "KNT",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 524,
              "slug": "lapai",
              "name": "Lapai",
              "code": "LAP",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 525,
              "slug": "lavun",
              "name": "Lavun",
              "code": "KUG",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 526,
              "slug": "magama",
              "name": "Magama",
              "code": "NAS",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 527,
              "slug": "mariga",
              "name": "Mariga",
              "code": "BMG",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 528,
              "slug": "mashegu",
              "name": "Mashegu",
              "code": "MSG",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 529,
              "slug": "mokwa",
              "name": "Mokwa",
              "code": "MKW",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 530,
              "slug": "paikoro",
              "name": "Paikoro",
              "code": "PAK",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 531,
              "slug": "rafi",
              "name": "Rafi",
              "code": "KAG",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 532,
              "slug": "rijau",
              "name": "Rijau",
              "code": "RJA",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 533,
              "slug": "shiroro",
              "name": "Shiroro",
              "code": "KUT",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 534,
              "slug": "suleja",
              "name": "Suleja",
              "code": "SUL",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 535,
              "slug": "tafa",
              "name": "Tafa",
              "code": "WSE",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            },
            {
              "id": 536,
              "slug": "wushishi",
              "name": "Wushishi",
              "code": "WSU",
              "state": "Niger",
              "state_id": 27,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76783,
              "name": "Auna",
              "latitude": 10.18805,
              "longitude": 4.72318,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76787,
              "name": "Babana",
              "latitude": 10.42949,
              "longitude": 3.81495,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76790,
              "name": "Badeggi",
              "latitude": 9.0563,
              "longitude": 6.143,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76795,
              "name": "Baro",
              "latitude": 8.61565,
              "longitude": 6.4185,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76812,
              "name": "Bokani",
              "latitude": 9.43333,
              "longitude": 5.2,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76847,
              "name": "Duku",
              "latitude": 11.2361,
              "longitude": 4.90727,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76907,
              "name": "Ibeto",
              "latitude": 10.48536,
              "longitude": 5.14501,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76986,
              "name": "Konkwesso",
              "latitude": 10.84686,
              "longitude": 4.09835,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76987,
              "name": "Kontagora",
              "latitude": 10.40319,
              "longitude": 5.4708,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76994,
              "name": "Kusheriki",
              "latitude": 10.53283,
              "longitude": 6.44222,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 76995,
              "name": "Kuta",
              "latitude": 9.86864,
              "longitude": 6.71042,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 77007,
              "name": "Lapai",
              "latitude": 9.04439,
              "longitude": 6.57089,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 77029,
              "name": "Minna",
              "latitude": 9.61524,
              "longitude": 6.54776,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 77039,
              "name": "New Shagunnu",
              "latitude": 10.33957,
              "longitude": 4.4688,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 77108,
              "name": "Suleja",
              "latitude": 9.18059,
              "longitude": 7.17939,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 77112,
              "name": "Tegina",
              "latitude": 10.0706,
              "longitude": 6.1906,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 77124,
              "name": "Ukata",
              "latitude": 10.83122,
              "longitude": 5.82494,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 77135,
              "name": "Wawa",
              "latitude": 9.90222,
              "longitude": 4.41917,
              "state_id": 317,
              "state_code": "NI"
            },
            {
              "id": 77152,
              "name": "Zungeru",
              "latitude": 9.80726,
              "longitude": 6.15238,
              "state_id": 317,
              "state_code": "NI"
            }
          ]
        },
        {
          "id": 302,
          "name": "Plateau",
          "iso2": "PL",
          "country_code": "NG",
          "latitude": 9.2182093,
          "longitude": 9.5179488,
          "lgas": [
            {
              "id": 627,
              "slug": "bassa",
              "name": "Bassa",
              "code": "BSA",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 628,
              "slug": "bokkos",
              "name": "Bokkos",
              "code": "BKK",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 629,
              "slug": "jos-east",
              "name": "Jos East",
              "code": "ANW",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 630,
              "slug": "jos-north",
              "name": "Jos North",
              "code": "JJN",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 631,
              "slug": "jos-south",
              "name": "Jos South",
              "code": "BUU",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 632,
              "slug": "kanam",
              "name": "Kanam",
              "code": "DNG",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 633,
              "slug": "kanke",
              "name": "Kanke",
              "code": "KWK",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 634,
              "slug": "langtang-north",
              "name": "Langtang North",
              "code": "LGT",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 635,
              "slug": "langtang-south",
              "name": "Langtang South",
              "code": "MBD",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 636,
              "slug": "mangu",
              "name": "Mangu",
              "code": "MGU",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 637,
              "slug": "mikang",
              "name": "Mikang",
              "code": "TNK",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 638,
              "slug": "pankshin",
              "name": "Pankshin",
              "code": "PKN",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 639,
              "slug": "riyom",
              "name": "Riyom",
              "code": "RYM",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 640,
              "slug": "shendam",
              "name": "Shendam",
              "code": "SHD",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            },
            {
              "id": 641,
              "slug": "wase",
              "name": "Wase",
              "code": "WAS",
              "state": "Plateau",
              "state_id": 32,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76771,
              "name": "Amper",
              "latitude": 9.35509,
              "longitude": 9.70121,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 76817,
              "name": "Bukuru",
              "latitude": 9.79399,
              "longitude": 8.86397,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 76841,
              "name": "Dengi",
              "latitude": 9.36872,
              "longitude": 9.96223,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 76963,
              "name": "Jos",
              "latitude": 9.92849,
              "longitude": 8.89212,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 76999,
              "name": "Kwolla",
              "latitude": 8.90361,
              "longitude": 9.29086,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 77006,
              "name": "Langtang",
              "latitude": 9.14164,
              "longitude": 9.79101,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 77084,
              "name": "Pankshin",
              "latitude": 9.32541,
              "longitude": 9.4352,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 77085,
              "name": "Panyam",
              "latitude": 9.40756,
              "longitude": 9.21481,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 77130,
              "name": "Vom",
              "latitude": 9.7291,
              "longitude": 8.79138,
              "state_id": 302,
              "state_code": "PL"
            },
            {
              "id": 77144,
              "name": "Yelwa",
              "latitude": 8.83333,
              "longitude": 9.63333,
              "state_id": 302,
              "state_code": "PL"
            }
          ]
        },
        {
          "id": 298,
          "name": "Kogi",
          "iso2": "KO",
          "country_code": "NG",
          "latitude": 7.7337325,
          "longitude": 6.6905836,
          "lgas": [
            {
              "id": 449,
              "slug": "adavi",
              "name": "Adavi",
              "code": "GMN",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 450,
              "slug": "ajaokuta",
              "name": "Ajaokuta",
              "code": "AJA",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 451,
              "slug": "ankpa",
              "name": "Ankpa",
              "code": "KPA",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 452,
              "slug": "bassa",
              "name": "Bassa",
              "code": "BSA",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 453,
              "slug": "dekina",
              "name": "Dekina",
              "code": "DKN",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 454,
              "slug": "ibaji",
              "name": "Ibaji",
              "code": "NDG",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 455,
              "slug": "idah",
              "name": "Idah",
              "code": "DAH",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 456,
              "slug": "igalamela-odolu",
              "name": "Igalamela Odolu",
              "code": "AJK",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 457,
              "slug": "ijumu",
              "name": "Ijumu",
              "code": "JMU",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 458,
              "slug": "kabba-bunu",
              "name": "Kabba/Bunu",
              "code": "KAB",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 459,
              "slug": "lokoja",
              "name": "Lokoja",
              "code": "LKJ",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 460,
              "slug": "mopa-muro",
              "name": "Mopa Muro",
              "code": "MPA",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 461,
              "slug": "ofu",
              "name": "Ofu",
              "code": "KFU",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 462,
              "slug": "ogori-magongo",
              "name": "Ogori/Magongo",
              "code": "KG",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 463,
              "slug": "okehi",
              "name": "Okehi",
              "code": "KKH",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 464,
              "slug": "okene",
              "name": "Okene",
              "code": "KNE",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 465,
              "slug": "olamaboro",
              "name": "Olamaboro",
              "code": "LAM",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 466,
              "slug": "omala",
              "name": "Omala",
              "code": "BJK",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 467,
              "slug": "yagba-east",
              "name": "Yagba East",
              "code": "ERE",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            },
            {
              "id": 468,
              "slug": "yagba-west",
              "name": "Yagba West",
              "code": "ERE",
              "state": "Kogi",
              "state_id": 23,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76747,
              "name": "Abocho",
              "latitude": 7.5677,
              "longitude": 6.9863,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76753,
              "name": "Adoru",
              "latitude": 6.97694,
              "longitude": 7.16262,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76774,
              "name": "Ankpa",
              "latitude": 7.40249,
              "longitude": 7.63196,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76816,
              "name": "Bugana",
              "latitude": 7.99917,
              "longitude": 7.58361,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76840,
              "name": "Dekina",
              "latitude": 7.68967,
              "longitude": 7.0438,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76854,
              "name": "Egbe",
              "latitude": 8.21667,
              "longitude": 5.51667,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76909,
              "name": "Icheu",
              "latitude": 7.7067,
              "longitude": 6.7718,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76910,
              "name": "Idah",
              "latitude": 7.11345,
              "longitude": 6.73866,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76951,
              "name": "Isanlu-Itedoijowa",
              "latitude": 8.27445,
              "longitude": 5.83528,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76964,
              "name": "Kabba",
              "latitude": 7.82719,
              "longitude": 6.07502,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 76988,
              "name": "Koton-Karfe",
              "latitude": 8.0912,
              "longitude": 6.79782,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 77011,
              "name": "Lokoja",
              "latitude": 7.79688,
              "longitude": 6.74048,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 77052,
              "name": "Ogaminana",
              "latitude": 7.59383,
              "longitude": 6.21798,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 77054,
              "name": "Ogurugu",
              "latitude": 6.78636,
              "longitude": 6.95017,
              "state_id": 298,
              "state_code": "KO"
            },
            {
              "id": 77061,
              "name": "Okene",
              "latitude": 7.55122,
              "longitude": 6.23589,
              "state_id": 298,
              "state_code": "KO"
            }
          ]
        },
        {
          "id": 291,
          "name": "Benue",
          "iso2": "BE",
          "country_code": "NG",
          "latitude": 7.3369024,
          "longitude": 8.7403687,
          "lgas": [
            {
              "id": 115,
              "slug": "ado",
              "name": "Ado",
              "code": "GMU",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 116,
              "slug": "agatu",
              "name": "Agatu",
              "code": "GTU",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 117,
              "slug": "apa",
              "name": "Apa",
              "code": "GKP",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 118,
              "slug": "buruku",
              "name": "Buruku",
              "code": "BKB",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 119,
              "slug": "gboko",
              "name": "Gboko",
              "code": "GBK",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 120,
              "slug": "guma",
              "name": "Guma",
              "code": "YGJ",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 121,
              "slug": "gwer-east",
              "name": "Gwer East",
              "code": "ALD",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 122,
              "slug": "gwer-west",
              "name": "Gwer West",
              "code": "NAK",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 123,
              "slug": "katsina-ala",
              "name": "Katsina-Ala",
              "code": "KAL",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 124,
              "slug": "konshisha",
              "name": "Konshisha",
              "code": "TSE",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 125,
              "slug": "kwande",
              "name": "Kwande",
              "code": "WDP",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 126,
              "slug": "logo",
              "name": "Logo",
              "code": "GBG",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 127,
              "slug": "makurdi",
              "name": "Makurdi",
              "code": "MKD",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 128,
              "slug": "obi",
              "name": "Obi",
              "code": "NBB",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 129,
              "slug": "ogbadibo",
              "name": "Ogbadibo",
              "code": "BGT",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 130,
              "slug": "ohimini",
              "name": "Ohimini",
              "code": "DKP",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 131,
              "slug": "oju",
              "name": "Oju",
              "code": "JUX",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 132,
              "slug": "okpokwu",
              "name": "Okpokwu",
              "code": "PKG",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 133,
              "slug": "tarka",
              "name": "Tarka",
              "code": "WNN",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 134,
              "slug": "ukum",
              "name": "Ukum",
              "code": "UKM",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 135,
              "slug": "ushongo",
              "name": "Ushongo",
              "code": "SEL",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            },
            {
              "id": 136,
              "slug": "vandeikya",
              "name": "Vandeikya",
              "code": "VDY",
              "state": "Benue",
              "state_id": 7,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76767,
              "name": "Aliade",
              "latitude": 7.29627,
              "longitude": 8.48278,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 76811,
              "name": "Boju",
              "latitude": 7.35572,
              "longitude": 7.89303,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 76922,
              "name": "Igbor",
              "latitude": 7.45123,
              "longitude": 8.60805,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 77021,
              "name": "Makurdi",
              "latitude": 7.73375,
              "longitude": 8.52139,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 77049,
              "name": "Ochobo",
              "latitude": 7.18045,
              "longitude": 7.9824,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 77077,
              "name": "Otukpa",
              "latitude": 7.10168,
              "longitude": 7.65945,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 77110,
              "name": "Takum",
              "latitude": 7.26667,
              "longitude": 9.98333,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 77121,
              "name": "Ugbokpo",
              "latitude": 7.65321,
              "longitude": 7.8841,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 77142,
              "name": "Yandev",
              "latitude": 7.36308,
              "longitude": 9.04235,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 77149,
              "name": "Zaki Biam",
              "latitude": 7.50671,
              "longitude": 9.6104,
              "state_id": 291,
              "state_code": "BE"
            },
            {
              "id": 149066,
              "name": "Gboko",
              "latitude": 7.3315953,
              "longitude": 8.9760068,
              "state_id": 291,
              "state_code": "BE"
            }
          ]
        }
      ]
    },
    {
      "name": "North East",
      "code": "NORTH_EAST",
      "states": [
        {
          "id": 320,
          "name": "Adamawa",
          "iso2": "AD",
          "country_code": "NG",
          "latitude": 9.3264751,
          "longitude": 12.3983853,
          "lgas": [
            {
              "id": 18,
              "slug": "demsa",
              "name": "Demsa",
              "code": "DSA",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 19,
              "slug": "fufore",
              "name": "Fufore",
              "code": "FUR",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 20,
              "slug": "ganye",
              "name": "Ganye",
              "code": "GAN",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 21,
              "slug": "gombi",
              "name": "Gombi",
              "code": "GMB",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 22,
              "slug": "hong",
              "name": "Hong",
              "code": "HNG",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 23,
              "slug": "jada",
              "name": "Jada",
              "code": "JAD",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 24,
              "slug": "madagali",
              "name": "Madagali",
              "code": "MDG",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 25,
              "slug": "maiha",
              "name": "Maiha",
              "code": "MAH",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 26,
              "slug": "mayo-belwa",
              "name": "Mayo Belwa",
              "code": "MWA",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 27,
              "slug": "michika",
              "name": "Michika",
              "code": "MCH",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 28,
              "slug": "mubi-north",
              "name": "Mubi North",
              "code": "MUB",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 29,
              "slug": "mubi-south",
              "name": "Mubi South",
              "code": "GYL",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 30,
              "slug": "numan",
              "name": "Numan",
              "code": "NUM",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 31,
              "slug": "shelleng",
              "name": "Shelleng",
              "code": "SHG",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 32,
              "slug": "song",
              "name": "Song",
              "code": "SNG",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 33,
              "slug": "toungo",
              "name": "Toungo",
              "code": "TNG",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 34,
              "slug": "yola-north",
              "name": "Yola North",
              "code": "MUB",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            },
            {
              "id": 35,
              "slug": "yola-south",
              "name": "Yola South",
              "code": "GYL",
              "state": "Adamawa",
              "state_id": 2,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76876,
              "name": "Ganye",
              "latitude": 8.43497,
              "longitude": 12.05107,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 76885,
              "name": "Gombi",
              "latitude": 10.16756,
              "longitude": 12.73684,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 76904,
              "name": "Holma",
              "latitude": 9.89863,
              "longitude": 13.0545,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 76962,
              "name": "Jimeta",
              "latitude": 9.27949,
              "longitude": 12.45819,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 77013,
              "name": "Madagali",
              "latitude": 10.88942,
              "longitude": 13.62832,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 77027,
              "name": "Mayo-Belwa",
              "latitude": 9.05421,
              "longitude": 12.05794,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 77035,
              "name": "Mubi",
              "latitude": 10.26858,
              "longitude": 13.26701,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 77041,
              "name": "Ngurore",
              "latitude": 9.28871,
              "longitude": 12.24026,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 77046,
              "name": "Numan",
              "latitude": 9.46374,
              "longitude": 12.03062,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 77114,
              "name": "Toungo",
              "latitude": 8.11733,
              "longitude": 12.04611,
              "state_id": 320,
              "state_code": "AD"
            },
            {
              "id": 77146,
              "name": "Yola",
              "latitude": 9.20839,
              "longitude": 12.48146,
              "state_id": 320,
              "state_code": "AD"
            }
          ]
        },
        {
          "id": 312,
          "name": "Bauchi",
          "iso2": "BA",
          "country_code": "NG",
          "latitude": 10.7760624,
          "longitude": 9.9991943,
          "lgas": [
            {
              "id": 88,
              "slug": "alkaleri",
              "name": "Alkaleri",
              "code": "ALK",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 89,
              "slug": "bauchi",
              "name": "Bauchi",
              "code": "BAU",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 90,
              "slug": "bogoro",
              "name": "Bogoro",
              "code": "BGR",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 91,
              "slug": "darazo",
              "name": "Darazo",
              "code": "DRZ",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 92,
              "slug": "dass",
              "name": "Dass",
              "code": "DAS",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 93,
              "slug": "gamawa",
              "name": "Gamawa",
              "code": "GAM",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 94,
              "slug": "ganjuwa",
              "name": "Ganjuwa",
              "code": "GJW",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 95,
              "slug": "giade",
              "name": "Giade",
              "code": "GYD",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 96,
              "slug": "itas-gadau",
              "name": "Itas/Gadau",
              "code": "TSG",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 97,
              "slug": "jamaare",
              "name": "Jama'are",
              "code": "JMA",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 98,
              "slug": "katagum",
              "name": "Katagum",
              "code": "KTG",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 99,
              "slug": "kirfi",
              "name": "Kirfi",
              "code": "KRF",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 100,
              "slug": "misau",
              "name": "Misau",
              "code": "MSA",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 101,
              "slug": "ningi",
              "name": "Ningi",
              "code": "NNG",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 102,
              "slug": "shira",
              "name": "Shira",
              "code": "SHR",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 103,
              "slug": "tafawa-balewa",
              "name": "Tafawa Balewa",
              "code": "TFB",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 104,
              "slug": "toro",
              "name": "Toro",
              "code": "TRR",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 105,
              "slug": "warji",
              "name": "Warji",
              "code": "WRJ",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 106,
              "slug": "zaki",
              "name": "Zaki",
              "code": "ZAK",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76786,
              "name": "Azare",
              "latitude": 11.67478,
              "longitude": 10.19069,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76796,
              "name": "Bauchi",
              "latitude": 10.31032,
              "longitude": 9.84388,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76810,
              "name": "Boi",
              "latitude": 9.56109,
              "longitude": 9.50154,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76818,
              "name": "Bununu",
              "latitude": 9.88224,
              "longitude": 9.68058,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76835,
              "name": "Darazo",
              "latitude": 10.9992,
              "longitude": 10.41062,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76836,
              "name": "Dass",
              "latitude": 10.00065,
              "longitude": 9.51596,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76843,
              "name": "Dindima",
              "latitude": 10.22629,
              "longitude": 10.15132,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76844,
              "name": "Disina",
              "latitude": 11.48135,
              "longitude": 9.91903,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76871,
              "name": "Gabarin",
              "latitude": 11.1093,
              "longitude": 10.4441,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76898,
              "name": "Gwaram",
              "latitude": 10.23295,
              "longitude": 10.28572,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76978,
              "name": "Kari",
              "latitude": 11.2471,
              "longitude": 10.561,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77005,
              "name": "Lame",
              "latitude": 10.44154,
              "longitude": 9.23955,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77009,
              "name": "Lere",
              "latitude": 9.71052,
              "longitude": 9.34029,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77015,
              "name": "Madara",
              "latitude": 11.7798,
              "longitude": 10.4479,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77031,
              "name": "Misau",
              "latitude": 11.3137,
              "longitude": 10.46664,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77095,
              "name": "Sade",
              "latitude": 11.3595,
              "longitude": 10.6732,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77140,
              "name": "Yamrat",
              "latitude": 10.11161,
              "longitude": 9.82604,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77141,
              "name": "Yanda Bayo",
              "latitude": 11.5071,
              "longitude": 10.7459,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77147,
              "name": "Yuli",
              "latitude": 9.69707,
              "longitude": 10.2735,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77148,
              "name": "Zadawa",
              "latitude": 11.4496,
              "longitude": 10.3672,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77150,
              "name": "Zalanga",
              "latitude": 10.61432,
              "longitude": 10.17647,
              "state_id": 312,
              "state_code": "BA"
            }
          ]
        },
        {
          "id": 307,
          "name": "Borno",
          "iso2": "BO",
          "country_code": "NG",
          "latitude": 11.8846356,
          "longitude": 13.1519665,
          "lgas": [
            {
              "id": 137,
              "slug": "abadam",
              "name": "Abadam",
              "code": "ADM",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 138,
              "slug": "askira-uba",
              "name": "Askira/Uba",
              "code": "ASU",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 139,
              "slug": "bama",
              "name": "Bama",
              "code": "BAM",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 140,
              "slug": "bayo",
              "name": "Bayo",
              "code": "BAY",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 141,
              "slug": "biu",
              "name": "Biu",
              "code": "BBU",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 142,
              "slug": "chibok",
              "name": "Chibok",
              "code": "CBK",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 143,
              "slug": "damboa",
              "name": "Damboa",
              "code": "DAM",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 144,
              "slug": "dikwa",
              "name": "Dikwa",
              "code": "DKW",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 145,
              "slug": "gubio",
              "name": "Gubio",
              "code": "GUB",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 146,
              "slug": "guzamala",
              "name": "Guzamala",
              "code": "GZM",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 147,
              "slug": "gwoza",
              "name": "Gwoza",
              "code": "GZA",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 148,
              "slug": "hawul",
              "name": "Hawul",
              "code": "HWL",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 149,
              "slug": "jere",
              "name": "Jere",
              "code": "JRE",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 150,
              "slug": "kaga",
              "name": "Kaga",
              "code": "KGG",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 151,
              "slug": "kala-balge",
              "name": "Kala/Balge",
              "code": "KBG",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 152,
              "slug": "konduga",
              "name": "Konduga",
              "code": "KDG",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 153,
              "slug": "kukawa",
              "name": "Kukawa",
              "code": "KWA",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 154,
              "slug": "kwaya-kusar",
              "name": "Kwaya Kusar",
              "code": "KWY",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 155,
              "slug": "mafa",
              "name": "Mafa",
              "code": "MAF",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 156,
              "slug": "magumeri",
              "name": "Magumeri",
              "code": "MGM",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 157,
              "slug": "maiduguri",
              "name": "Maiduguri",
              "code": "MAG",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 158,
              "slug": "marte",
              "name": "Marte",
              "code": "MAR",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 159,
              "slug": "mobbar",
              "name": "Mobbar",
              "code": "MBR",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 160,
              "slug": "monguno",
              "name": "Monguno",
              "code": "MNG",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 161,
              "slug": "ngala",
              "name": "Ngala",
              "code": "NGL",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 162,
              "slug": "nganzai",
              "name": "Nganzai",
              "code": "NGZ",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            },
            {
              "id": 163,
              "slug": "shani",
              "name": "Shani",
              "code": "SHN",
              "state": "Borno",
              "state_id": 8,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76793,
              "name": "Bama",
              "latitude": 11.52134,
              "longitude": 13.68952,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76801,
              "name": "Benisheikh",
              "latitude": 11.80919,
              "longitude": 12.49151,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76808,
              "name": "Biu",
              "latitude": 10.61285,
              "longitude": 12.19458,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76814,
              "name": "Bornu Yassu",
              "latitude": 12.27503,
              "longitude": 12.56856,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76825,
              "name": "Damasak",
              "latitude": 13.10518,
              "longitude": 12.50854,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76827,
              "name": "Damboa",
              "latitude": 11.15534,
              "longitude": 12.75638,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76842,
              "name": "Dikwa",
              "latitude": 12.03609,
              "longitude": 13.91815,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76874,
              "name": "Gamboru",
              "latitude": 12.37299,
              "longitude": 14.2069,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76901,
              "name": "Gwoza",
              "latitude": 11.08313,
              "longitude": 13.69595,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 76991,
              "name": "Kukawa",
              "latitude": 12.92475,
              "longitude": 13.56617,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77016,
              "name": "Magumeri",
              "latitude": 12.11451,
              "longitude": 12.8262,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77018,
              "name": "Maiduguri",
              "latitude": 11.84692,
              "longitude": 13.15712,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77024,
              "name": "Marte",
              "latitude": 12.36532,
              "longitude": 13.8293,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77030,
              "name": "Miringa",
              "latitude": 10.73115,
              "longitude": 12.14626,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77033,
              "name": "Monguno",
              "latitude": 12.67059,
              "longitude": 13.61224,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77040,
              "name": "Ngala",
              "latitude": 12.34053,
              "longitude": 14.1867,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77101,
              "name": "Shaffa",
              "latitude": 10.50673,
              "longitude": 12.33315,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77103,
              "name": "Shani",
              "latitude": 10.21824,
              "longitude": 12.06059,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77113,
              "name": "Tokombere",
              "latitude": 11.22135,
              "longitude": 13.48783,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77117,
              "name": "Uba",
              "latitude": 10.45509,
              "longitude": 13.22233,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77138,
              "name": "Wuyo",
              "latitude": 10.38522,
              "longitude": 11.69678,
              "state_id": 307,
              "state_code": "BO"
            },
            {
              "id": 77139,
              "name": "Yajiwa",
              "latitude": 11.38623,
              "longitude": 12.71992,
              "state_id": 307,
              "state_code": "BO"
            }
          ]
        },
        {
          "id": 310,
          "name": "Gombe",
          "iso2": "GO",
          "country_code": "NG",
          "latitude": 10.3637795,
          "longitude": 11.1927587,
          "lgas": [
            {
              "id": 274,
              "slug": "akko",
              "name": "Akko",
              "code": "AKK",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 275,
              "slug": "balanga",
              "name": "Balanga",
              "code": "BLG",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 276,
              "slug": "billiri",
              "name": "Billiri",
              "code": "BLR",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 277,
              "slug": "dukku",
              "name": "Dukku",
              "code": "DKU",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 278,
              "slug": "funakaye",
              "name": "Funakaye",
              "code": "FKY",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 279,
              "slug": "gombe",
              "name": "Gombe",
              "code": "GME",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 280,
              "slug": "kaltungo",
              "name": "Kaltungo",
              "code": "KLT",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 281,
              "slug": "kwami",
              "name": "Kwami",
              "code": "KWM",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 282,
              "slug": "nafada",
              "name": "Nafada",
              "code": "NFD",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            },
            {
              "id": 283,
              "slug": "shongom",
              "name": "Shongom",
              "code": "SHM",
              "state": "Gombe",
              "state_id": 16,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76763,
              "name": "Akko",
              "latitude": 10.28899,
              "longitude": 10.9732,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76794,
              "name": "Bara",
              "latitude": 10.37444,
              "longitude": 10.72884,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76802,
              "name": "Billiri",
              "latitude": 9.86545,
              "longitude": 11.22624,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76823,
              "name": "Dadiya",
              "latitude": 9.61667,
              "longitude": 11.43333,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76839,
              "name": "Deba",
              "latitude": 10.21187,
              "longitude": 11.3871,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76846,
              "name": "Dukku",
              "latitude": 10.82379,
              "longitude": 10.77221,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76877,
              "name": "Garko",
              "latitude": 10.17506,
              "longitude": 11.16458,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76884,
              "name": "Gombe",
              "latitude": 10.28969,
              "longitude": 11.16729,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76903,
              "name": "Hinna",
              "latitude": 10.30426,
              "longitude": 11.49905,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76968,
              "name": "Kafarati",
              "latitude": 10.38304,
              "longitude": 11.09567,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76973,
              "name": "Kaltungo",
              "latitude": 9.81998,
              "longitude": 11.30871,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 76993,
              "name": "Kumo",
              "latitude": 10.04807,
              "longitude": 11.21055,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 77037,
              "name": "Nafada",
              "latitude": 11.09596,
              "longitude": 11.33261,
              "state_id": 310,
              "state_code": "GO"
            },
            {
              "id": 77088,
              "name": "Pindiga",
              "latitude": 9.98433,
              "longitude": 10.95229,
              "state_id": 310,
              "state_code": "GO"
            }
          ]
        },
        {
          "id": 319,
          "name": "Taraba",
          "iso2": "TA",
          "country_code": "NG",
          "latitude": 7.9993616,
          "longitude": 10.7739863,
          "lgas": [
            {
              "id": 686,
              "slug": "ardo-kola",
              "name": "Ardo Kola",
              "code": "ARD",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 687,
              "slug": "bali",
              "name": "Bali",
              "code": "BAL",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 688,
              "slug": "donga",
              "name": "Donga",
              "code": "DGA",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 689,
              "slug": "gashaka",
              "name": "Gashaka",
              "code": "GKA",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 690,
              "slug": "gassol",
              "name": "Gassol",
              "code": "GAS",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 691,
              "slug": "ibi",
              "name": "Ibi",
              "code": "BBB",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 692,
              "slug": "jalingo",
              "name": "Jalingo",
              "code": "JAL",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 693,
              "slug": "karim-lamido",
              "name": "Karim Lamido",
              "code": "KLD",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 694,
              "slug": "lau",
              "name": "Lau",
              "code": "LAU",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 695,
              "slug": "sardauna",
              "name": "Sardauna",
              "code": "SDA",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 696,
              "slug": "takum",
              "name": "Takum",
              "code": "TTM",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 697,
              "slug": "ussa",
              "name": "Ussa",
              "code": "USS",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 698,
              "slug": "wukari",
              "name": "Wukari",
              "code": "WKR",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 699,
              "slug": "yorro",
              "name": "Yorro",
              "code": "YRR",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            },
            {
              "id": 700,
              "slug": "zing",
              "name": "Zing",
              "code": "TZG",
              "state": "Taraba",
              "state_id": 35,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76792,
              "name": "Baissa",
              "latitude": 7.23087,
              "longitude": 10.62444,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 76797,
              "name": "Beli",
              "latitude": 7.85868,
              "longitude": 10.97187,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 76879,
              "name": "Gassol",
              "latitude": 8.53535,
              "longitude": 10.44615,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 76883,
              "name": "Gembu",
              "latitude": 6.72556,
              "longitude": 11.25652,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 76908,
              "name": "Ibi",
              "latitude": 8.18122,
              "longitude": 9.74431,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 76957,
              "name": "Jalingo",
              "latitude": 8.89367,
              "longitude": 11.3596,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 77008,
              "name": "Lau",
              "latitude": 9.20827,
              "longitude": 11.27541,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 77036,
              "name": "Mutum Biyu",
              "latitude": 8.64138,
              "longitude": 10.77355,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 77092,
              "name": "Riti",
              "latitude": 7.90844,
              "longitude": 9.61688,
              "state_id": 319,
              "state_code": "TA"
            },
            {
              "id": 77136,
              "name": "Wukari",
              "latitude": 7.87139,
              "longitude": 9.77786,
              "state_id": 319,
              "state_code": "TA"
            }
          ]
        },
        {
          "id": 297,
          "name": "Yobe",
          "iso2": "YO",
          "country_code": "NG",
          "latitude": 12.293876,
          "longitude": 11.4390411,
          "lgas": [
            {
              "id": 701,
              "slug": "bade",
              "name": "Bade",
              "code": "GSH",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 702,
              "slug": "bursari",
              "name": "Bursari",
              "code": "DPH",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 703,
              "slug": "damaturu",
              "name": "Damaturu",
              "code": "DTR",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 704,
              "slug": "fika",
              "name": "Fika",
              "code": "FKA",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 705,
              "slug": "fune",
              "name": "Fune",
              "code": "FUN",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 706,
              "slug": "geidam",
              "name": "Geidam",
              "code": "GDM",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 707,
              "slug": "gujba",
              "name": "Gujba",
              "code": "GJB",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 708,
              "slug": "gulani",
              "name": "Gulani",
              "code": "GLN",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 709,
              "slug": "jakusko",
              "name": "Jakusko",
              "code": "JAK",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 710,
              "slug": "karasuwa",
              "name": "Karasuwa",
              "code": "KRS",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 711,
              "slug": "machina",
              "name": "Machina",
              "code": "MCN",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 712,
              "slug": "nangere",
              "name": "Nangere",
              "code": "NNR",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 713,
              "slug": "nguru",
              "name": "Nguru",
              "code": "NGU",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 714,
              "slug": "potiskum",
              "name": "Potiskum",
              "code": "PKM",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 715,
              "slug": "tarmuwa",
              "name": "Tarmuwa",
              "code": "TMW",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 716,
              "slug": "yunusari",
              "name": "Yunusari",
              "code": "YUN",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            },
            {
              "id": 717,
              "slug": "yusufari",
              "name": "Yusufari",
              "code": "YSF",
              "state": "Yobe",
              "state_id": 36,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76826,
              "name": "Damaturu",
              "latitude": 11.74697,
              "longitude": 11.96083,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76832,
              "name": "Dankalwa",
              "latitude": 11.74449,
              "longitude": 12.18545,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76834,
              "name": "Dapchi",
              "latitude": 12.49536,
              "longitude": 11.49977,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76837,
              "name": "Daura",
              "latitude": 11.5541,
              "longitude": 11.406,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76869,
              "name": "Fika",
              "latitude": 11.377,
              "longitude": 11.23746,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76878,
              "name": "Gashua",
              "latitude": 12.87398,
              "longitude": 11.04057,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76882,
              "name": "Geidam",
              "latitude": 12.89439,
              "longitude": 11.92649,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76886,
              "name": "Goniri",
              "latitude": 11.48451,
              "longitude": 12.31264,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76888,
              "name": "Gorgoram",
              "latitude": 12.63958,
              "longitude": 10.70422,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76890,
              "name": "Gujba",
              "latitude": 11.49959,
              "longitude": 11.93396,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76900,
              "name": "Gwio Kura",
              "latitude": 12.67479,
              "longitude": 11.0669,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 76992,
              "name": "Kumagunnam",
              "latitude": 13.15498,
              "longitude": 10.63468,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 77003,
              "name": "Lajere",
              "latitude": 11.98022,
              "longitude": 11.44002,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 77012,
              "name": "Machina",
              "latitude": 13.13639,
              "longitude": 10.04924,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 77042,
              "name": "Nguru",
              "latitude": 12.87695,
              "longitude": 10.45536,
              "state_id": 297,
              "state_code": "YO"
            },
            {
              "id": 77089,
              "name": "Potiskum",
              "latitude": 11.71391,
              "longitude": 11.08108,
              "state_id": 297,
              "state_code": "YO"
            }
          ]
        }
      ]
    },
    {
      "name": "North West",
      "code": "NORTH_WEST",
      "states": [
        {
          "id": 294,
          "name": "Kaduna",
          "iso2": "KD",
          "country_code": "NG",
          "latitude": 10.3764006,
          "longitude": 7.7094537,
          "lgas": [
            {
              "id": 333,
              "slug": "birnin-gwari",
              "name": "Birnin Gwari",
              "code": "BNG",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 334,
              "slug": "chikun",
              "name": "Chikun",
              "code": "KJM",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 335,
              "slug": "giwa",
              "name": "Giwa",
              "code": "GKW",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 336,
              "slug": "igabi",
              "name": "Igabi",
              "code": "TRK",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 337,
              "slug": "ikara",
              "name": "Ikara",
              "code": "KAR",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 338,
              "slug": "jaba",
              "name": "Jaba",
              "code": "KWB",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 339,
              "slug": "jemaa",
              "name": "Jema'a",
              "code": "KAF",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 340,
              "slug": "kachia",
              "name": "Kachia",
              "code": "KCH",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 341,
              "slug": "kaduna-north",
              "name": "Kaduna North",
              "code": "DKA",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 342,
              "slug": "kaduna-south",
              "name": "Kaduna South",
              "code": "MKA",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 343,
              "slug": "kagarko",
              "name": "Kagarko",
              "code": "KGK",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 344,
              "slug": "kajuru",
              "name": "Kajuru",
              "code": "KJR",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 345,
              "slug": "kaura",
              "name": "Kaura",
              "code": "KRA",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 346,
              "slug": "kauru",
              "name": "Kauru",
              "code": "KRU",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 347,
              "slug": "kubau",
              "name": "Kubau",
              "code": "ANC",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 348,
              "slug": "kudan",
              "name": "Kudan",
              "code": "HKY",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 349,
              "slug": "lere",
              "name": "Lere",
              "code": "SNK",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 350,
              "slug": "makarfi",
              "name": "Makarfi",
              "code": "MKR",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 351,
              "slug": "sabon-gari",
              "name": "Sabon Gari",
              "code": "SBG",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 352,
              "slug": "sanga",
              "name": "Sanga",
              "code": "GWT",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 353,
              "slug": "soba",
              "name": "Soba",
              "code": "MGN",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 354,
              "slug": "zangon-kataf",
              "name": "Zangon Kataf",
              "code": "ZKW",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            },
            {
              "id": 355,
              "slug": "zaria",
              "name": "Zaria",
              "code": "ZAR",
              "state": "Kaduna",
              "state_id": 19,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76772,
              "name": "Anchau",
              "latitude": 10.96245,
              "longitude": 8.39233,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76819,
              "name": "Burumburum",
              "latitude": 11.39106,
              "longitude": 8.72341,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76849,
              "name": "Dutsen Wai",
              "latitude": 10.85009,
              "longitude": 8.199,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76905,
              "name": "Hunkuyi",
              "latitude": 11.2668,
              "longitude": 7.64916,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76965,
              "name": "Kachia",
              "latitude": 9.87342,
              "longitude": 7.95407,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76966,
              "name": "Kaduna",
              "latitude": 10.52641,
              "longitude": 7.43879,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76967,
              "name": "Kafanchan",
              "latitude": 9.58126,
              "longitude": 8.2926,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76970,
              "name": "Kagoro",
              "latitude": 9.60776,
              "longitude": 8.39043,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76972,
              "name": "Kajuru",
              "latitude": 10.32281,
              "longitude": 7.68462,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 76989,
              "name": "Kujama",
              "latitude": 10.45767,
              "longitude": 7.63808,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 77010,
              "name": "Lere",
              "latitude": 10.38584,
              "longitude": 8.57286,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 77023,
              "name": "Mando",
              "latitude": 10.71667,
              "longitude": 6.56667,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 77098,
              "name": "Saminaka",
              "latitude": 10.41227,
              "longitude": 8.68748,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 77105,
              "name": "Soba",
              "latitude": 10.98133,
              "longitude": 8.05749,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 77106,
              "name": "Sofo-Birnin-Gwari",
              "latitude": 11.01537,
              "longitude": 6.78036,
              "state_id": 294,
              "state_code": "KD"
            },
            {
              "id": 77151,
              "name": "Zaria",
              "latitude": 11.11128,
              "longitude": 7.7227,
              "state_id": 294,
              "state_code": "KD"
            }
          ]
        },
        {
          "id": 300,
          "name": "Kano",
          "iso2": "KN",
          "country_code": "NG",
          "latitude": 11.7470698,
          "longitude": 8.5247107,
          "lgas": [
            {
              "id": 356,
              "slug": "ajingi",
              "name": "Ajingi",
              "code": "AJG",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 357,
              "slug": "albasu",
              "name": "Albasu",
              "code": "ABS",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 358,
              "slug": "bagwai",
              "name": "Bagwai",
              "code": "BGW",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 359,
              "slug": "bebeji",
              "name": "Bebeji",
              "code": "BBJ",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 360,
              "slug": "bichi",
              "name": "Bichi",
              "code": "BCH",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 361,
              "slug": "bunkure",
              "name": "Bunkure",
              "code": "BNK",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 362,
              "slug": "dala",
              "name": "Dala",
              "code": "DAL",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 363,
              "slug": "doguwa",
              "name": "Doguwa",
              "code": "DGW",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 364,
              "slug": "fagge",
              "name": "Fagge",
              "code": "FGE",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 365,
              "slug": "gabasawa",
              "name": "Gabasawa",
              "code": "DSW",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 366,
              "slug": "garko",
              "name": "Garko",
              "code": "GAK",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 367,
              "slug": "gaya",
              "name": "Gaya",
              "code": "GYA",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 368,
              "slug": "gezawa",
              "name": "Gezawa",
              "code": "GZW",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 369,
              "slug": "gwale",
              "name": "Gwale",
              "code": "GWL",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 370,
              "slug": "gwarzo",
              "name": "Gwarzo",
              "code": "GRZ",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 371,
              "slug": "kabo",
              "name": "Kabo",
              "code": "KBK",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 372,
              "slug": "kano-municipal",
              "name": "Kano Municipal",
              "code": "KMC",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 373,
              "slug": "karaye",
              "name": "Karaye",
              "code": "KRY",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 374,
              "slug": "kibiya",
              "name": "Kibiya",
              "code": "KBY",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 375,
              "slug": "kiru",
              "name": "Kiru",
              "code": "KKU",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 376,
              "slug": "kumbotso",
              "name": "Kumbotso",
              "code": "KBT",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 377,
              "slug": "kunchi",
              "name": "Kunchi",
              "code": "KNC",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 378,
              "slug": "kura",
              "name": "Kura",
              "code": "KUR",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 379,
              "slug": "madobi",
              "name": "Madobi",
              "code": "MDB",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 380,
              "slug": "makoda",
              "name": "Makoda",
              "code": "MKK",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 381,
              "slug": "minjibir",
              "name": "Minjibir",
              "code": "MJB",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 382,
              "slug": "nasarawa",
              "name": "Nasarawa",
              "code": "NSW",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 383,
              "slug": "rano",
              "name": "Rano",
              "code": "RAN",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 384,
              "slug": "rimin-gado",
              "name": "Rimin Gado",
              "code": "RMG",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 385,
              "slug": "rogo",
              "name": "Rogo",
              "code": "RGG",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 386,
              "slug": "shanono",
              "name": "Shanono",
              "code": "SNN",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 387,
              "slug": "sumaila",
              "name": "Sumaila",
              "code": "SML",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 388,
              "slug": "takai",
              "name": "Takai",
              "code": "TAK",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 389,
              "slug": "tarauni",
              "name": "Tarauni",
              "code": "TRN",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 390,
              "slug": "tofa",
              "name": "Tofa",
              "code": "TEA",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 391,
              "slug": "tsanyawa",
              "name": "Tsanyawa",
              "code": "TYW",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 392,
              "slug": "tudun-wada",
              "name": "Tudun Wada",
              "code": "TWD",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 393,
              "slug": "ungogo",
              "name": "Ungogo",
              "code": "UGG",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 394,
              "slug": "warawa",
              "name": "Warawa",
              "code": "WRA",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            },
            {
              "id": 395,
              "slug": "wudil",
              "name": "Wudil",
              "code": "WDR",
              "state": "Kano",
              "state_id": 20,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76828,
              "name": "Dan Gora",
              "latitude": 11.53485,
              "longitude": 8.15224,
              "state_id": 300,
              "state_code": "KN"
            },
            {
              "id": 76880,
              "name": "Gaya",
              "latitude": 11.86064,
              "longitude": 9.0027,
              "state_id": 300,
              "state_code": "KN"
            },
            {
              "id": 76977,
              "name": "Kano",
              "latitude": 12.00012,
              "longitude": 8.51672,
              "state_id": 300,
              "state_code": "KN"
            }
          ]
        },
        {
          "id": 313,
          "name": "Katsina",
          "iso2": "KT",
          "country_code": "NG",
          "latitude": 12.3796707,
          "longitude": 7.6305748,
          "lgas": [
            {
              "id": 396,
              "slug": "bakori",
              "name": "Bakori",
              "code": "BKR",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 397,
              "slug": "batagarawa",
              "name": "Batagarawa",
              "code": "BAT",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 398,
              "slug": "batsari",
              "name": "Batsari",
              "code": "BTR",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 399,
              "slug": "baure",
              "name": "Baure",
              "code": "BRE",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 400,
              "slug": "bindawa",
              "name": "Bindawa",
              "code": "BDW",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 401,
              "slug": "charanchi",
              "name": "Charanchi",
              "code": "CRC",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 402,
              "slug": "dan-musa",
              "name": "Dan Musa",
              "code": "DMS",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 403,
              "slug": "dandume",
              "name": "Dandume",
              "code": "DDM",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 404,
              "slug": "danja",
              "name": "Danja",
              "code": "DJA",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 405,
              "slug": "daura",
              "name": "Daura",
              "code": "DRA",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 406,
              "slug": "dutsi",
              "name": "Dutsi",
              "code": "DTS",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 407,
              "slug": "dutsin-ma",
              "name": "Dutsin Ma",
              "code": "DTM",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 408,
              "slug": "faskari",
              "name": "Faskari",
              "code": "FSK",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 409,
              "slug": "funtua",
              "name": "Funtua",
              "code": "FTA",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 410,
              "slug": "ingawa",
              "name": "Ingawa",
              "code": "NGW",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 411,
              "slug": "jibia",
              "name": "Jibia",
              "code": "JBY",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 412,
              "slug": "kafur",
              "name": "Kafur",
              "code": "KFR",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 413,
              "slug": "kaita",
              "name": "Kaita",
              "code": "KAT",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 414,
              "slug": "kankara",
              "name": "Kankara",
              "code": "KKR",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 415,
              "slug": "kankia",
              "name": "Kankia",
              "code": "KNK",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 416,
              "slug": "katsina",
              "name": "Katsina",
              "code": "KTN",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 417,
              "slug": "kurfi",
              "name": "Kurfi",
              "code": "KUF",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 418,
              "slug": "kusada",
              "name": "Kusada",
              "code": "KSD",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 419,
              "slug": "maiadua",
              "name": "Mai'Adua",
              "code": "NDW",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 420,
              "slug": "malumfashi",
              "name": "Malumfashi",
              "code": "MLF",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 421,
              "slug": "mani",
              "name": "Mani",
              "code": "MAN",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 422,
              "slug": "mashi",
              "name": "Mashi",
              "code": "MSH",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 423,
              "slug": "matazu",
              "name": "Matazu",
              "code": "MTZ",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 424,
              "slug": "musawa",
              "name": "Musawa",
              "code": "MSW",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 425,
              "slug": "rimi",
              "name": "Rimi",
              "code": "RMY",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 426,
              "slug": "sabuwa",
              "name": "Sabuwa",
              "code": "SBA",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 427,
              "slug": "safana",
              "name": "Safana",
              "code": "SFN",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 428,
              "slug": "sandamu",
              "name": "Sandamu",
              "code": "SDM",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            },
            {
              "id": 429,
              "slug": "zango",
              "name": "Zango",
              "code": "ZNG",
              "state": "Katsina",
              "state_id": 21,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76831,
              "name": "Danja",
              "latitude": 11.3771,
              "longitude": 7.56097,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76833,
              "name": "Dankama",
              "latitude": 13.29782,
              "longitude": 7.79492,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76838,
              "name": "Daura",
              "latitude": 13.03299,
              "longitude": 8.32351,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76850,
              "name": "Dutsin-Ma",
              "latitude": 12.45392,
              "longitude": 7.49723,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76870,
              "name": "Funtua",
              "latitude": 11.47196,
              "longitude": 7.30699,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76887,
              "name": "Gora",
              "latitude": 11.91294,
              "longitude": 7.66531,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76960,
              "name": "Jibia",
              "latitude": 13.09378,
              "longitude": 7.22624,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76961,
              "name": "Jikamshi",
              "latitude": 12.17328,
              "longitude": 7.77424,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76976,
              "name": "Kankara",
              "latitude": 11.93114,
              "longitude": 7.41115,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 76979,
              "name": "Katsina",
              "latitude": 12.99082,
              "longitude": 7.60177,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 77026,
              "name": "Mashi",
              "latitude": 12.98044,
              "longitude": 7.94703,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 77093,
              "name": "Ruma",
              "latitude": 12.8626,
              "longitude": 7.23469,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 77094,
              "name": "Runka",
              "latitude": 12.44788,
              "longitude": 7.30918,
              "state_id": 313,
              "state_code": "KT"
            },
            {
              "id": 77131,
              "name": "Wagini",
              "latitude": 12.68781,
              "longitude": 7.19579,
              "state_id": 313,
              "state_code": "KT"
            }
          ]
        },
        {
          "id": 288,
          "name": "Jigawa",
          "iso2": "JI",
          "country_code": "NG",
          "latitude": 12.228012,
          "longitude": 9.5615867,
          "lgas": [
            {
              "id": 308,
              "slug": "auyo",
              "name": "Auyo",
              "code": "AUY",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 309,
              "slug": "babura",
              "name": "Babura",
              "code": "BBR",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 310,
              "slug": "birnin-kudu",
              "name": "Birnin Kudu",
              "code": "BKD",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 311,
              "slug": "buji",
              "name": "Buji",
              "code": "BUJ",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 312,
              "slug": "dutse",
              "name": "Dutse",
              "code": "DTU",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 313,
              "slug": "gagarawa",
              "name": "Gagarawa",
              "code": "GGW",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 314,
              "slug": "garki",
              "name": "Garki",
              "code": "GRK",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 315,
              "slug": "gumel",
              "name": "Gumel",
              "code": "GML",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 316,
              "slug": "guri",
              "name": "Guri",
              "code": "GRR",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 317,
              "slug": "gwaram",
              "name": "Gwaram",
              "code": "GRM",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 318,
              "slug": "gwiwa",
              "name": "Gwiwa",
              "code": "GWW",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 319,
              "slug": "hadejia",
              "name": "Hadejia",
              "code": "HJA",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 320,
              "slug": "jahun",
              "name": "Jahun",
              "code": "JHN",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 321,
              "slug": "kafin-hausa",
              "name": "Kafin Hausa",
              "code": "KHS",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 322,
              "slug": "kaugama",
              "name": "Kaugama",
              "code": "KGM",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 323,
              "slug": "kazaure",
              "name": "Kazaure",
              "code": "KZR",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 324,
              "slug": "kiyawa",
              "name": "Kiyawa",
              "code": "KYW",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 325,
              "slug": "maigatari",
              "name": "Maigatari",
              "code": "MGR",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 326,
              "slug": "malam-madori",
              "name": "Malam Madori",
              "code": "MMR",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 327,
              "slug": "miga",
              "name": "Miga",
              "code": "MGA",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 328,
              "slug": "ringim",
              "name": "Ringim",
              "code": "RNG",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 329,
              "slug": "roni",
              "name": "Roni",
              "code": "RRN",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 330,
              "slug": "sule-tankarkar",
              "name": "Sule Tankarkar",
              "code": "STK",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 331,
              "slug": "taura",
              "name": "Taura",
              "code": "TAR",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            },
            {
              "id": 332,
              "slug": "yankwashi",
              "name": "Yankwashi",
              "code": "YKS",
              "state": "Jigawa",
              "state_id": 18,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76788,
              "name": "Babura",
              "latitude": 12.77256,
              "longitude": 9.01525,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76806,
              "name": "Birnin Kudu",
              "latitude": 11.45207,
              "longitude": 9.47856,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76807,
              "name": "Birniwa",
              "latitude": 12.7907,
              "longitude": 10.23614,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76848,
              "name": "Dutse",
              "latitude": 11.75618,
              "longitude": 9.33896,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76872,
              "name": "Gagarawa",
              "latitude": 12.40848,
              "longitude": 9.52881,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76892,
              "name": "Gumel",
              "latitude": 12.6269,
              "longitude": 9.38807,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76897,
              "name": "Gwaram",
              "latitude": 11.27727,
              "longitude": 9.88385,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76902,
              "name": "Hadejia",
              "latitude": 12.45347,
              "longitude": 10.04115,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76969,
              "name": "Kafin Hausa",
              "latitude": 12.23933,
              "longitude": 9.91105,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76981,
              "name": "Kazaure",
              "latitude": 12.64846,
              "longitude": 8.41178,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 76985,
              "name": "Kiyawa",
              "latitude": 11.78442,
              "longitude": 9.6069,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 77022,
              "name": "Mallammaduri",
              "latitude": 12.56427,
              "longitude": 9.95727,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 77091,
              "name": "Ringim",
              "latitude": 12.15143,
              "longitude": 9.16216,
              "state_id": 288,
              "state_code": "JI"
            },
            {
              "id": 77097,
              "name": "Samamiya",
              "latitude": 11.34873,
              "longitude": 9.63989,
              "state_id": 288,
              "state_code": "JI"
            }
          ]
        },
        {
          "id": 290,
          "name": "Kebbi",
          "iso2": "KE",
          "country_code": "NG",
          "latitude": 11.4942003,
          "longitude": 4.2333355,
          "lgas": [
            {
              "id": 430,
              "slug": "argungu",
              "name": "Argungu",
              "code": "ARG",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 431,
              "slug": "augie",
              "name": "Augie",
              "code": "AUG",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 432,
              "slug": "bagudo",
              "name": "Bagudo",
              "code": "BDG",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 433,
              "slug": "birnin-kebbi",
              "name": "Birnin Kebbi",
              "code": "BRK",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 434,
              "slug": "bunza",
              "name": "Bunza",
              "code": "BNZ",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 435,
              "slug": "dandi",
              "name": "Dandi",
              "code": "KMB",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 436,
              "slug": "fakai",
              "name": "Fakai",
              "code": "MHT",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 437,
              "slug": "gwandu",
              "name": "Gwandu",
              "code": "GWN",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 438,
              "slug": "jega",
              "name": "Jega",
              "code": "JEG",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 439,
              "slug": "kalgo",
              "name": "Kalgo",
              "code": "KLG",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 440,
              "slug": "koko-besse",
              "name": "Koko/Besse",
              "code": "BES",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 441,
              "slug": "maiyama",
              "name": "Maiyama",
              "code": "MYM",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 442,
              "slug": "ngaski",
              "name": "Ngaski",
              "code": "WRR",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 443,
              "slug": "sakaba",
              "name": "Sakaba",
              "code": "DRD",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 444,
              "slug": "shanga",
              "name": "Shanga",
              "code": "SNA",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 445,
              "slug": "suru",
              "name": "Suru",
              "code": "DKG",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 446,
              "slug": "wasagu-danko",
              "name": "Wasagu/Danko",
              "code": "RBH",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 447,
              "slug": "yauri",
              "name": "Yauri",
              "code": "YLW",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            },
            {
              "id": 448,
              "slug": "zuru",
              "name": "Zuru",
              "code": "ZUR",
              "state": "Kebbi",
              "state_id": 22,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76778,
              "name": "Argungu",
              "latitude": 12.74482,
              "longitude": 4.52514,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76791,
              "name": "Bagudo",
              "latitude": 11.40351,
              "longitude": 4.22571,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76798,
              "name": "Bena",
              "latitude": 11.28444,
              "longitude": 5.93472,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76803,
              "name": "Bin Yauri",
              "latitude": 10.7823,
              "longitude": 4.81135,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76805,
              "name": "Birnin Kebbi",
              "latitude": 12.45389,
              "longitude": 4.1975,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76822,
              "name": "Dabai",
              "latitude": 11.47651,
              "longitude": 5.20625,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76824,
              "name": "Dakingari",
              "latitude": 11.64809,
              "longitude": 4.06177,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76891,
              "name": "Gulma",
              "latitude": 12.64231,
              "longitude": 4.35545,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76896,
              "name": "Gwandu",
              "latitude": 12.50204,
              "longitude": 4.64295,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76959,
              "name": "Jega",
              "latitude": 12.22336,
              "longitude": 4.37971,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76974,
              "name": "Kamba",
              "latitude": 11.85172,
              "longitude": 3.65478,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76975,
              "name": "Kangiwa",
              "latitude": 12.55339,
              "longitude": 3.81814,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 76983,
              "name": "Kende",
              "latitude": 11.51966,
              "longitude": 4.2603,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 77017,
              "name": "Mahuta",
              "latitude": 11.55338,
              "longitude": 4.98138,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 77019,
              "name": "Maiyama",
              "latitude": 12.08225,
              "longitude": 4.36907,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 77102,
              "name": "Shanga",
              "latitude": 11.21374,
              "longitude": 4.57941,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 77134,
              "name": "Wasagu",
              "latitude": 11.3764,
              "longitude": 5.79536,
              "state_id": 290,
              "state_code": "KE"
            },
            {
              "id": 77153,
              "name": "Zuru",
              "latitude": 11.43522,
              "longitude": 5.23494,
              "state_id": 290,
              "state_code": "KE"
            }
          ]
        },
        {
          "id": 292,
          "name": "Sokoto",
          "iso2": "SO",
          "country_code": "NG",
          "latitude": 13.0533143,
          "longitude": 5.3222722,
          "lgas": [
            {
              "id": 664,
              "slug": "binji",
              "name": "Binji",
              "code": "BNJ",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 665,
              "slug": "bodinga",
              "name": "Bodinga",
              "code": "BDN",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 666,
              "slug": "dange-shuni",
              "name": "Dange Shuni",
              "code": "DGS",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 667,
              "slug": "gada",
              "name": "Gada",
              "code": "GAD",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 668,
              "slug": "goronyo",
              "name": "Goronyo",
              "code": "GRY",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 669,
              "slug": "gudu",
              "name": "Gudu",
              "code": "BLE",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 670,
              "slug": "gwadabawa",
              "name": "Gwadabawa",
              "code": "GWD",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 671,
              "slug": "illela",
              "name": "Illela",
              "code": "LLA",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 672,
              "slug": "isa",
              "name": "Isa",
              "code": "SAA",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 673,
              "slug": "kebbe",
              "name": "Kebbe",
              "code": "KBE",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 674,
              "slug": "kware",
              "name": "Kware",
              "code": "KWR",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 675,
              "slug": "rabah",
              "name": "Rabah",
              "code": "RBA",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 676,
              "slug": "sabon-birni",
              "name": "Sabon Birni",
              "code": "SBN",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 677,
              "slug": "shagari",
              "name": "Shagari",
              "code": "SGR",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 678,
              "slug": "silame",
              "name": "Silame",
              "code": "SLM",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 679,
              "slug": "sokoto-north",
              "name": "Sokoto North",
              "code": "SKL",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 680,
              "slug": "sokoto-south",
              "name": "Sokoto South",
              "code": "SRZ",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 681,
              "slug": "tambuwal",
              "name": "Tambuwal",
              "code": "TBW",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 682,
              "slug": "tangaza",
              "name": "Tangaza",
              "code": "TGZ",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 683,
              "slug": "tureta",
              "name": "Tureta",
              "code": "TRT",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 684,
              "slug": "wurno",
              "name": "Wurno",
              "code": "WRN",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            },
            {
              "id": 685,
              "slug": "yabo",
              "name": "Yabo",
              "code": "YYB",
              "state": "Sokoto",
              "state_id": 34,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76804,
              "name": "Binji",
              "latitude": 13.22294,
              "longitude": 4.90888,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 76830,
              "name": "Dange",
              "latitude": 12.85313,
              "longitude": 5.34572,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 76875,
              "name": "Gandi",
              "latitude": 12.96358,
              "longitude": 5.74337,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 76889,
              "name": "Goronyo",
              "latitude": 13.44226,
              "longitude": 5.67234,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 76895,
              "name": "Gwadabawa",
              "latitude": 13.35819,
              "longitude": 5.23812,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 76943,
              "name": "Illela",
              "latitude": 13.73064,
              "longitude": 5.29777,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 77090,
              "name": "Rabah",
              "latitude": 13.12257,
              "longitude": 5.50762,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 77107,
              "name": "Sokoto",
              "latitude": 13.06269,
              "longitude": 5.24322,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 77111,
              "name": "Tambuwal",
              "latitude": 12.40592,
              "longitude": 4.64605,
              "state_id": 292,
              "state_code": "SO"
            },
            {
              "id": 77137,
              "name": "Wurno",
              "latitude": 13.29048,
              "longitude": 5.42373,
              "state_id": 292,
              "state_code": "SO"
            }
          ]
        },
        {
          "id": 299,
          "name": "Zamfara",
          "iso2": "ZA",
          "country_code": "NG",
          "latitude": 12.1221805,
          "longitude": 6.2235819,
          "lgas": [
            {
              "id": 718,
              "slug": "anka",
              "name": "Anka",
              "code": "ANK",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 719,
              "slug": "bakura",
              "name": "Bakura",
              "code": "BKA",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 720,
              "slug": "bukkuyum",
              "name": "Bukkuyum",
              "code": "BKM",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 721,
              "slug": "bungudu",
              "name": "Bungudu",
              "code": "BUG",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 722,
              "slug": "gummi",
              "name": "Gummi",
              "code": "GMM",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 723,
              "slug": "gusau",
              "name": "Gusau",
              "code": "GUS",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 724,
              "slug": "kaura-namoda",
              "name": "Kaura Namoda",
              "code": "KRN",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 725,
              "slug": "maradun",
              "name": "Maradun",
              "code": "MRD",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 726,
              "slug": "maru",
              "name": "Maru",
              "code": "MRR",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 727,
              "slug": "shinkafi",
              "name": "Shinkafi",
              "code": "MRR",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 728,
              "slug": "talata-mafara",
              "name": "Talata Mafara",
              "code": "TMA",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            },
            {
              "id": 729,
              "slug": "zurmi",
              "name": "Zurmi",
              "code": "ZRM",
              "state": "Zamfara",
              "state_id": 37,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76773,
              "name": "Anka",
              "latitude": 12.11347,
              "longitude": 5.92681,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 76829,
              "name": "Dan Sadau",
              "latitude": 11.29621,
              "longitude": 6.4952,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 76893,
              "name": "Gummi",
              "latitude": 12.14484,
              "longitude": 5.11776,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 76894,
              "name": "Gusau",
              "latitude": 12.17024,
              "longitude": 6.66412,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 76980,
              "name": "Kaura Namoda",
              "latitude": 12.59371,
              "longitude": 6.58648,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 76998,
              "name": "Kwatarkwashi",
              "latitude": 12.14082,
              "longitude": 6.82196,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 77025,
              "name": "Maru",
              "latitude": 12.3336,
              "longitude": 6.40372,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 77034,
              "name": "Moriki",
              "latitude": 12.87405,
              "longitude": 6.48754,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 77100,
              "name": "Sauri",
              "latitude": 11.72655,
              "longitude": 6.78374,
              "state_id": 299,
              "state_code": "ZA"
            },
            {
              "id": 77115,
              "name": "Tsafe",
              "latitude": 11.95775,
              "longitude": 6.92083,
              "state_id": 299,
              "state_code": "ZA"
            }
          ]
        }
      ]
    },
    {
      "name": "South East",
      "code": "SOUTH_EAST",
      "states": [
        {
          "id": 303,
          "name": "Abia",
          "iso2": "AB",
          "country_code": "NG",
          "latitude": 5.4527354,
          "longitude": 7.5248414,
          "lgas": [
            {
              "id": 1,
              "slug": "aba-north",
              "name": "Aba North",
              "code": "EZA",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 2,
              "slug": "aba-south",
              "name": "Aba South",
              "code": "ABA",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 3,
              "slug": "arochukwu",
              "name": "Arochukwu",
              "code": "ACH",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 4,
              "slug": "bende",
              "name": "Bende",
              "code": "BND",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 5,
              "slug": "ikwuano",
              "name": "Ikwuano",
              "code": "KWU",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 6,
              "slug": "isiala-ngwa-north",
              "name": "Isiala Ngwa North",
              "code": "KPU",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 7,
              "slug": "isiala-ngwa-south",
              "name": "Isiala Ngwa South",
              "code": "MBA",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 8,
              "slug": "isuikwuato",
              "name": "Isuikwuato",
              "code": "MBL",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 9,
              "slug": "obi-ngwa",
              "name": "Obi Ngwa",
              "code": "NGK",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 10,
              "slug": "ohafia",
              "name": "Ohafia",
              "code": "HAF",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 11,
              "slug": "osisioma",
              "name": "Osisioma",
              "code": "SSM",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 12,
              "slug": "ugwunagbo",
              "name": "Ugwunagbo",
              "code": "GWB",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 13,
              "slug": "ukwa-west",
              "name": "Ukwa West",
              "code": "KKE",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 14,
              "slug": "ukwa-east",
              "name": "Ukwa East",
              "code": "KEK",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 15,
              "slug": "umu-nneochi",
              "name": "Umu Nneochi",
              "code": "UNC",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 16,
              "slug": "umuahia-south",
              "name": "Umuahia South",
              "code": "APR",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            },
            {
              "id": 17,
              "slug": "umuahia-north",
              "name": "Umuahia North",
              "code": "UMA",
              "state": "Abia",
              "state_id": 1,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76744,
              "name": "Aba",
              "latitude": 5.10658,
              "longitude": 7.36667,
              "state_id": 303,
              "state_code": "AB"
            },
            {
              "id": 76769,
              "name": "Amaigbo",
              "latitude": 5.78917,
              "longitude": 7.83829,
              "state_id": 303,
              "state_code": "AB"
            },
            {
              "id": 76779,
              "name": "Arochukwu",
              "latitude": 5.38941,
              "longitude": 7.91235,
              "state_id": 303,
              "state_code": "AB"
            },
            {
              "id": 76799,
              "name": "Bende",
              "latitude": 5.55874,
              "longitude": 7.63359,
              "state_id": 303,
              "state_code": "AB"
            },
            {
              "id": 77057,
              "name": "Ohafia-Ifigh",
              "latitude": 5.61455,
              "longitude": 7.81191,
              "state_id": 303,
              "state_code": "AB"
            },
            {
              "id": 77125,
              "name": "Umuahia",
              "latitude": 5.52491,
              "longitude": 7.49461,
              "state_id": 303,
              "state_code": "AB"
            }
          ]
        },
        {
          "id": 315,
          "name": "Anambra",
          "iso2": "AN",
          "country_code": "NG",
          "latitude": 6.2208997,
          "longitude": 6.9369559,
          "lgas": [
            {
              "id": 67,
              "slug": "aguata",
              "name": "Aguata",
              "code": "AGU",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 68,
              "slug": "anambra-east",
              "name": "Anambra East",
              "code": "AAH",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 69,
              "slug": "anambra-west",
              "name": "Anambra West",
              "code": "NZM",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 70,
              "slug": "anaocha",
              "name": "Anaocha",
              "code": "NEN",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 71,
              "slug": "awka-north",
              "name": "Awka North",
              "code": "ACA",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 72,
              "slug": "awka-south",
              "name": "Awka South",
              "code": "AWK",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 73,
              "slug": "ayamelum",
              "name": "Ayamelum",
              "code": "NKK",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 74,
              "slug": "dunukofia",
              "name": "Dunukofia",
              "code": "KPP",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 75,
              "slug": "ekwusigo",
              "name": "Ekwusigo",
              "code": "ZBL",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 76,
              "slug": "idemili-north",
              "name": "Idemili North",
              "code": "GDD",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 77,
              "slug": "idemili-south",
              "name": "Idemili South",
              "code": "JJT",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 78,
              "slug": "ihiala",
              "name": "Ihiala",
              "code": "HAL",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 79,
              "slug": "njikoka",
              "name": "Njikoka",
              "code": "ABN",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 80,
              "slug": "nnewi-north",
              "name": "Nnewi North",
              "code": "NNE",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 81,
              "slug": "nnewi-south",
              "name": "Nnewi South",
              "code": "ANU",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 82,
              "slug": "ogbaru",
              "name": "Ogbaru",
              "code": "ATN",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 83,
              "slug": "onitsha-north",
              "name": "Onitsha North",
              "code": "NSH",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 84,
              "slug": "onitsha-south",
              "name": "Onitsha South",
              "code": "FGG",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 85,
              "slug": "orumba-south",
              "name": "Orumba South",
              "code": "UMZ",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 86,
              "slug": "orumba-north",
              "name": "Orumba North",
              "code": "AJL",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            },
            {
              "id": 87,
              "slug": "oyi",
              "name": "Oyi",
              "code": "HTE",
              "state": "Anambra",
              "state_id": 4,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76759,
              "name": "Agulu",
              "latitude": 6.10045,
              "longitude": 7.061,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 76781,
              "name": "Atani",
              "latitude": 6.01277,
              "longitude": 6.74768,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 76785,
              "name": "Awka",
              "latitude": 6.21269,
              "longitude": 7.07199,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 76863,
              "name": "Enugu-Ukwu",
              "latitude": 6.17146,
              "longitude": 7.00525,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 76920,
              "name": "Igbo-Ukwu",
              "latitude": 6.01798,
              "longitude": 7.02027,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 76924,
              "name": "Ihiala",
              "latitude": 5.85475,
              "longitude": 6.85944,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 77043,
              "name": "Nkpor",
              "latitude": 6.15038,
              "longitude": 6.83042,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 77044,
              "name": "Nnewi",
              "latitude": 6.01962,
              "longitude": 6.91729,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 77068,
              "name": "Onitsha",
              "latitude": 6.14978,
              "longitude": 6.78569,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 77083,
              "name": "Ozubulu",
              "latitude": 5.95753,
              "longitude": 6.85305,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 77120,
              "name": "Uga",
              "latitude": 5.93576,
              "longitude": 7.0793,
              "state_id": 315,
              "state_code": "AN"
            },
            {
              "id": 77128,
              "name": "Uruobo-Okija",
              "latitude": 5.90016,
              "longitude": 6.84312,
              "state_id": 315,
              "state_code": "AN"
            }
          ]
        },
        {
          "id": 311,
          "name": "Ebonyi",
          "iso2": "EB",
          "country_code": "NG",
          "latitude": 6.2649232,
          "longitude": 8.0137302,
          "lgas": [
            {
              "id": 205,
              "slug": "abakaliki",
              "name": "Abakaliki",
              "code": "AKL",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 206,
              "slug": "afikpo-south",
              "name": "Afikpo South",
              "code": "EDA",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 207,
              "slug": "afikpo-north",
              "name": "Afikpo North",
              "code": "AFK",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 208,
              "slug": "ebonyi",
              "name": "Ebonyi",
              "code": "UGB",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 209,
              "slug": "ezza-north",
              "name": "Ezza North",
              "code": "EBJ",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 210,
              "slug": "ezza-south",
              "name": "Ezza South",
              "code": "NKE",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 211,
              "slug": "ikwo",
              "name": "Ikwo",
              "code": "CHR",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 212,
              "slug": "ishielu",
              "name": "Ishielu",
              "code": "ZLL",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 213,
              "slug": "ivo",
              "name": "Ivo",
              "code": "SKA",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 214,
              "slug": "izzi",
              "name": "Izzi",
              "code": "BKL",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 215,
              "slug": "ohaozara",
              "name": "Ohaozara",
              "code": "BZR",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 216,
              "slug": "ohaukwu",
              "name": "Ohaukwu",
              "code": "HKW",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            },
            {
              "id": 217,
              "slug": "onicha",
              "name": "Onicha",
              "code": "NCA",
              "state": "Ebonyi",
              "state_id": 11,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76745,
              "name": "Abakaliki",
              "latitude": 6.32485,
              "longitude": 8.11368,
              "state_id": 311,
              "state_code": "EB"
            },
            {
              "id": 76754,
              "name": "Afikpo",
              "latitude": 5.89258,
              "longitude": 7.93534,
              "state_id": 311,
              "state_code": "EB"
            },
            {
              "id": 76852,
              "name": "Effium",
              "latitude": 6.63105,
              "longitude": 8.05814,
              "state_id": 311,
              "state_code": "EB"
            },
            {
              "id": 76867,
              "name": "Ezza-Ohu",
              "latitude": 6.44094,
              "longitude": 8.08432,
              "state_id": 311,
              "state_code": "EB"
            },
            {
              "id": 76954,
              "name": "Isieke",
              "latitude": 6.38186,
              "longitude": 8.03736,
              "state_id": 311,
              "state_code": "EB"
            }
          ]
        },
        {
          "id": 289,
          "name": "Enugu",
          "iso2": "EN",
          "country_code": "NG",
          "latitude": 6.536353,
          "longitude": 7.4356194,
          "lgas": [
            {
              "id": 251,
              "slug": "aninri",
              "name": "Aninri",
              "code": "DBR",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 252,
              "slug": "awgu",
              "name": "Awgu",
              "code": "AWG",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 253,
              "slug": "enugu-east",
              "name": "Enugu East",
              "code": "NKW",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 254,
              "slug": "enugu-north",
              "name": "Enugu North",
              "code": "ENU",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 255,
              "slug": "enugu-south",
              "name": "Enugu South",
              "code": "UWN",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 256,
              "slug": "ezeagu",
              "name": "Ezeagu",
              "code": "AGW",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 257,
              "slug": "igbo-etiti",
              "name": "Igbo Etiti",
              "code": "GBD",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 258,
              "slug": "igbo-eze-north",
              "name": "Igbo Eze North",
              "code": "ENZ",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 259,
              "slug": "igbo-eze-south",
              "name": "Igbo Eze South",
              "code": "BBG",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 260,
              "slug": "isi-uzo",
              "name": "Isi Uzo",
              "code": "KEM",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 261,
              "slug": "nkanu-east",
              "name": "Nkanu East",
              "code": "MGL",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 262,
              "slug": "nkanu-west",
              "name": "Nkanu West",
              "code": "AGN",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 263,
              "slug": "nsukka",
              "name": "Nsukka",
              "code": "NSK",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 264,
              "slug": "oji-river",
              "name": "Oji River",
              "code": "JRV",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 265,
              "slug": "udenu",
              "name": "Udenu",
              "code": "BLF",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 266,
              "slug": "udi",
              "name": "Udi",
              "code": "UDD",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            },
            {
              "id": 267,
              "slug": "uzo-uwani",
              "name": "Uzo Uwani",
              "code": "UMU",
              "state": "Enugu",
              "state_id": 14,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76750,
              "name": "Adani",
              "latitude": 6.73971,
              "longitude": 7.01117,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76762,
              "name": "Ake-Eze",
              "latitude": 5.91677,
              "longitude": 7.67615,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76764,
              "name": "Aku",
              "latitude": 6.70902,
              "longitude": 7.31826,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76768,
              "name": "Amagunze",
              "latitude": 6.33063,
              "longitude": 7.65247,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76784,
              "name": "Awgu",
              "latitude": 6.07278,
              "longitude": 7.47739,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76855,
              "name": "Eha Amufu",
              "latitude": 6.65915,
              "longitude": 7.75961,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76861,
              "name": "Enugu",
              "latitude": 6.44132,
              "longitude": 7.49883,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76862,
              "name": "Enugu-Ezike",
              "latitude": 6.9827,
              "longitude": 7.45534,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76866,
              "name": "Ete",
              "latitude": 7.08956,
              "longitude": 7.45341,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 76933,
              "name": "Ikem",
              "latitude": 6.77993,
              "longitude": 7.71484,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 77028,
              "name": "Mberubu",
              "latitude": 6.1731,
              "longitude": 7.63017,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 77045,
              "name": "Nsukka",
              "latitude": 6.85783,
              "longitude": 7.39577,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 77048,
              "name": "Obolo-Eke (1)",
              "latitude": 6.88333,
              "longitude": 7.63333,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 77069,
              "name": "Opi",
              "latitude": 6.78223,
              "longitude": 7.43319,
              "state_id": 289,
              "state_code": "EN"
            },
            {
              "id": 77119,
              "name": "Udi",
              "latitude": 6.31592,
              "longitude": 7.42086,
              "state_id": 289,
              "state_code": "EN"
            }
          ]
        },
        {
          "id": 308,
          "name": "Imo",
          "iso2": "IM",
          "country_code": "NG",
          "latitude": 5.5720122,
          "longitude": 7.0588219,
          "lgas": [
            {
              "id": 284,
              "slug": "aboh-mbaise",
              "name": "Aboh Mbaise",
              "code": "ABB",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 285,
              "slug": "ahiazu-mbaise",
              "name": "Ahiazu Mbaise",
              "code": "AFR",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 286,
              "slug": "ehime-mbano",
              "name": "Ehime Mbano",
              "code": "EHM",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 287,
              "slug": "ideato-north",
              "name": "Ideato North",
              "code": "URU",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 288,
              "slug": "ideato-south",
              "name": "Ideato South",
              "code": "DFB",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 289,
              "slug": "ihitte-uboma",
              "name": "Ihitte/Uboma",
              "code": "EKE",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 290,
              "slug": "ikeduru",
              "name": "Ikeduru",
              "code": "KED",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 291,
              "slug": "isiala-mbano",
              "name": "Isiala Mbano",
              "code": "UML",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 292,
              "slug": "isu",
              "name": "Isu",
              "code": "UMD",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 293,
              "slug": "mbaitoli",
              "name": "Mbaitoli",
              "code": "NWA",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 294,
              "slug": "ngor-okpala",
              "name": "Ngor Okpala",
              "code": "NGN",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 295,
              "slug": "njaba",
              "name": "Njaba",
              "code": "UMK",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 296,
              "slug": "nkwerre",
              "name": "Nkwerre",
              "code": "NKR",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 297,
              "slug": "nwangele",
              "name": "Nwangele",
              "code": "AMG",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 298,
              "slug": "obowo",
              "name": "Obowo",
              "code": "TTK",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 299,
              "slug": "oguta",
              "name": "Oguta",
              "code": "GUA",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 300,
              "slug": "ohaji-egbema",
              "name": "Ohaji/Egbema",
              "code": "EBM",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 301,
              "slug": "okigwe",
              "name": "Okigwe",
              "code": "KGF",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 302,
              "slug": "orlu",
              "name": "Orlu",
              "code": "RLU",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 303,
              "slug": "orsu",
              "name": "Orsu",
              "code": "AWT",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 304,
              "slug": "oru-east",
              "name": "Oru East",
              "code": "MMA",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 305,
              "slug": "oru-west",
              "name": "Oru West",
              "code": "NGB",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 306,
              "slug": "owerri-north",
              "name": "Owerri North",
              "code": "RRT",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            },
            {
              "id": 307,
              "slug": "owerri-west",
              "name": "Owerri West",
              "code": "UMG",
              "state": "Imo",
              "state_id": 17,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76925,
              "name": "Iho",
              "latitude": 5.58225,
              "longitude": 7.09896,
              "state_id": 308,
              "state_code": "IM"
            },
            {
              "id": 77055,
              "name": "Oguta",
              "latitude": 5.71044,
              "longitude": 6.80936,
              "state_id": 308,
              "state_code": "IM"
            },
            {
              "id": 77062,
              "name": "Okigwe",
              "latitude": 5.82917,
              "longitude": 7.35056,
              "state_id": 308,
              "state_code": "IM"
            },
            {
              "id": 77073,
              "name": "Orlu",
              "latitude": 5.79565,
              "longitude": 7.03513,
              "state_id": 308,
              "state_code": "IM"
            },
            {
              "id": 77074,
              "name": "Orodo",
              "latitude": 5.61667,
              "longitude": 7.03333,
              "state_id": 308,
              "state_code": "IM"
            },
            {
              "id": 77078,
              "name": "Owerri",
              "latitude": 5.48363,
              "longitude": 7.03325,
              "state_id": 308,
              "state_code": "IM"
            }
          ]
        }
      ]
    },
    {
      "name": "South South",
      "code": "SOUTH_SOUTH",
      "states": [
        {
          "id": 304,
          "name": "Akwa Ibom",
          "iso2": "AK",
          "country_code": "NG",
          "latitude": 4.9057371,
          "longitude": 7.8536675,
          "lgas": [
            {
              "id": 36,
              "slug": "abak",
              "name": "Abak",
              "code": "ABK",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 37,
              "slug": "eastern-obolo",
              "name": "Eastern Obolo",
              "code": "KRT",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 38,
              "slug": "eket",
              "name": "Eket",
              "code": "KET",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 39,
              "slug": "esit-eket",
              "name": "Esit Eket",
              "code": "KST",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 40,
              "slug": "essien-udim",
              "name": "Essien Udim",
              "code": "AFH",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 41,
              "slug": "etim-ekpo",
              "name": "Etim Ekpo",
              "code": "AEE",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 42,
              "slug": "etinan",
              "name": "Etinan",
              "code": "ETN",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 43,
              "slug": "ibeno",
              "name": "Ibeno",
              "code": "PNG",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 44,
              "slug": "ibesikpo-asutan",
              "name": "Ibesikpo Asutan",
              "code": "NGD",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 45,
              "slug": "ibiono-ibom",
              "name": "Ibiono-Ibom",
              "code": "BMT",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 46,
              "slug": "ika",
              "name": "Ika",
              "code": "NYA",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 47,
              "slug": "ikono",
              "name": "Ikono",
              "code": "KKN",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 48,
              "slug": "ikot-abasi",
              "name": "Ikot Abasi",
              "code": "KTS",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 49,
              "slug": "ikot-ekpene",
              "name": "Ikot Ekpene",
              "code": "KTE",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 50,
              "slug": "ini",
              "name": "Ini",
              "code": "DRK",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 51,
              "slug": "itu",
              "name": "Itu",
              "code": "TTU",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 52,
              "slug": "mbo",
              "name": "Mbo",
              "code": "ENW",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 53,
              "slug": "mkpat-enin",
              "name": "Mkpat-Enin",
              "code": "MKP",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 54,
              "slug": "nsit-atai",
              "name": "Nsit-Atai",
              "code": "TAI",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 55,
              "slug": "nsit-ibom",
              "name": "Nsit-Ibom",
              "code": "AFG",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 56,
              "slug": "nsit-ubium",
              "name": "Nsit-Ubium",
              "code": "KTD",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 57,
              "slug": "obot-akara",
              "name": "Obot Akara",
              "code": "NTE",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 58,
              "slug": "okobo",
              "name": "Okobo",
              "code": "KPD",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 59,
              "slug": "onna",
              "name": "Onna",
              "code": "ABT",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 60,
              "slug": "oron",
              "name": "Oron",
              "code": "RNN",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 61,
              "slug": "oruk-anam",
              "name": "Oruk Anam",
              "code": "KTM",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 62,
              "slug": "udung-uko",
              "name": "Udung-Uko",
              "code": "EYF",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 63,
              "slug": "ukanafun",
              "name": "Ukanafun",
              "code": "KPK",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 64,
              "slug": "uruan",
              "name": "Uruan",
              "code": "DUU",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 65,
              "slug": "urue-offong-oruko",
              "name": "Urue-Offong/Oruko",
              "code": "UFG",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            },
            {
              "id": 66,
              "slug": "uyo",
              "name": "Uyo",
              "code": "UYY",
              "state": "Akwa Ibom",
              "state_id": 3,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76858,
              "name": "Eket",
              "latitude": 4.64231,
              "longitude": 7.92438,
              "state_id": 304,
              "state_code": "AK"
            },
            {
              "id": 76865,
              "name": "Esuk Oron",
              "latitude": 4.80293,
              "longitude": 8.25341,
              "state_id": 304,
              "state_code": "AK"
            },
            {
              "id": 76937,
              "name": "Ikot Ekpene",
              "latitude": 5.18194,
              "longitude": 7.71481,
              "state_id": 304,
              "state_code": "AK"
            },
            {
              "id": 76955,
              "name": "Itu",
              "latitude": 5.20131,
              "longitude": 7.98373,
              "state_id": 304,
              "state_code": "AK"
            },
            {
              "id": 77129,
              "name": "Uyo",
              "latitude": 5.05127,
              "longitude": 7.9335,
              "state_id": 304,
              "state_code": "AK"
            }
          ]
        },
        {
          "id": 312,
          "name": "Bauchi",
          "iso2": "BA",
          "country_code": "NG",
          "latitude": 10.7760624,
          "longitude": 9.9991943,
          "lgas": [
            {
              "id": 88,
              "slug": "alkaleri",
              "name": "Alkaleri",
              "code": "ALK",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 89,
              "slug": "bauchi",
              "name": "Bauchi",
              "code": "BAU",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 90,
              "slug": "bogoro",
              "name": "Bogoro",
              "code": "BGR",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 91,
              "slug": "darazo",
              "name": "Darazo",
              "code": "DRZ",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 92,
              "slug": "dass",
              "name": "Dass",
              "code": "DAS",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 93,
              "slug": "gamawa",
              "name": "Gamawa",
              "code": "GAM",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 94,
              "slug": "ganjuwa",
              "name": "Ganjuwa",
              "code": "GJW",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 95,
              "slug": "giade",
              "name": "Giade",
              "code": "GYD",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 96,
              "slug": "itas-gadau",
              "name": "Itas/Gadau",
              "code": "TSG",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 97,
              "slug": "jamaare",
              "name": "Jama'are",
              "code": "JMA",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 98,
              "slug": "katagum",
              "name": "Katagum",
              "code": "KTG",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 99,
              "slug": "kirfi",
              "name": "Kirfi",
              "code": "KRF",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 100,
              "slug": "misau",
              "name": "Misau",
              "code": "MSA",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 101,
              "slug": "ningi",
              "name": "Ningi",
              "code": "NNG",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 102,
              "slug": "shira",
              "name": "Shira",
              "code": "SHR",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 103,
              "slug": "tafawa-balewa",
              "name": "Tafawa Balewa",
              "code": "TFB",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 104,
              "slug": "toro",
              "name": "Toro",
              "code": "TRR",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 105,
              "slug": "warji",
              "name": "Warji",
              "code": "WRJ",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            },
            {
              "id": 106,
              "slug": "zaki",
              "name": "Zaki",
              "code": "ZAK",
              "state": "Bauchi",
              "state_id": 5,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76786,
              "name": "Azare",
              "latitude": 11.67478,
              "longitude": 10.19069,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76796,
              "name": "Bauchi",
              "latitude": 10.31032,
              "longitude": 9.84388,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76810,
              "name": "Boi",
              "latitude": 9.56109,
              "longitude": 9.50154,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76818,
              "name": "Bununu",
              "latitude": 9.88224,
              "longitude": 9.68058,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76835,
              "name": "Darazo",
              "latitude": 10.9992,
              "longitude": 10.41062,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76836,
              "name": "Dass",
              "latitude": 10.00065,
              "longitude": 9.51596,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76843,
              "name": "Dindima",
              "latitude": 10.22629,
              "longitude": 10.15132,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76844,
              "name": "Disina",
              "latitude": 11.48135,
              "longitude": 9.91903,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76871,
              "name": "Gabarin",
              "latitude": 11.1093,
              "longitude": 10.4441,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76898,
              "name": "Gwaram",
              "latitude": 10.23295,
              "longitude": 10.28572,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 76978,
              "name": "Kari",
              "latitude": 11.2471,
              "longitude": 10.561,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77005,
              "name": "Lame",
              "latitude": 10.44154,
              "longitude": 9.23955,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77009,
              "name": "Lere",
              "latitude": 9.71052,
              "longitude": 9.34029,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77015,
              "name": "Madara",
              "latitude": 11.7798,
              "longitude": 10.4479,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77031,
              "name": "Misau",
              "latitude": 11.3137,
              "longitude": 10.46664,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77095,
              "name": "Sade",
              "latitude": 11.3595,
              "longitude": 10.6732,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77140,
              "name": "Yamrat",
              "latitude": 10.11161,
              "longitude": 9.82604,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77141,
              "name": "Yanda Bayo",
              "latitude": 11.5071,
              "longitude": 10.7459,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77147,
              "name": "Yuli",
              "latitude": 9.69707,
              "longitude": 10.2735,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77148,
              "name": "Zadawa",
              "latitude": 11.4496,
              "longitude": 10.3672,
              "state_id": 312,
              "state_code": "BA"
            },
            {
              "id": 77150,
              "name": "Zalanga",
              "latitude": 10.61432,
              "longitude": 10.17647,
              "state_id": 312,
              "state_code": "BA"
            }
          ]
        },
        {
          "id": 314,
          "name": "Cross River",
          "iso2": "CR",
          "country_code": "NG",
          "latitude": 5.8701724,
          "longitude": 8.5988014,
          "lgas": [
            {
              "id": 164,
              "slug": "abi",
              "name": "Abi",
              "code": "TGD",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 165,
              "slug": "akamkpa",
              "name": "Akamkpa",
              "code": "KAM",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 166,
              "slug": "akpabuyo",
              "name": "Akpabuyo",
              "code": "KTA",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 167,
              "slug": "bakassi",
              "name": "Bakassi",
              "code": "BKS",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 168,
              "slug": "bekwarra",
              "name": "Bekwarra",
              "code": "ABE",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 169,
              "slug": "biase",
              "name": "Biase",
              "code": "AKP",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 170,
              "slug": "boki",
              "name": "Boki",
              "code": "BJE",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 171,
              "slug": "calabar-south",
              "name": "Calabar South",
              "code": "ANA",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 172,
              "slug": "etung",
              "name": "Etung",
              "code": "EFE",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 173,
              "slug": "ikom",
              "name": "Ikom",
              "code": "KMM",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 174,
              "slug": "obanliku",
              "name": "Obanliku",
              "code": "BNS",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 175,
              "slug": "obubra",
              "name": "Obubra",
              "code": "BRA",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 176,
              "slug": "obudu",
              "name": "Obudu",
              "code": "UDU",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 177,
              "slug": "odukpani",
              "name": "Odukpani",
              "code": "DUK",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 178,
              "slug": "ogoja",
              "name": "Ogoja",
              "code": "GGJ",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            },
            {
              "id": 179,
              "slug": "yala",
              "name": "Yala",
              "code": "CKK",
              "state": "Cross River",
              "state_id": 9,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76761,
              "name": "Akankpa",
              "latitude": 5.1264,
              "longitude": 8.1898,
              "state_id": 314,
              "state_code": "CR"
            },
            {
              "id": 76821,
              "name": "Calabar",
              "latitude": 4.95893,
              "longitude": 8.32695,
              "state_id": 314,
              "state_code": "CR"
            },
            {
              "id": 76873,
              "name": "Gakem",
              "latitude": 6.76963,
              "longitude": 8.9912,
              "state_id": 314,
              "state_code": "CR"
            },
            {
              "id": 76931,
              "name": "Ikang",
              "latitude": 4.78978,
              "longitude": 8.5316,
              "state_id": 314,
              "state_code": "CR"
            },
            {
              "id": 77122,
              "name": "Ugep",
              "latitude": 5.80865,
              "longitude": 8.08098,
              "state_id": 314,
              "state_code": "CR"
            }
          ]
        },
        {
          "id": 316,
          "name": "Delta",
          "iso2": "DE",
          "country_code": "NG",
          "latitude": 33.7453784,
          "longitude": -90.7354508,
          "lgas": [
            {
              "id": 180,
              "slug": "aniocha-north",
              "name": "Aniocha North",
              "code": "SLK",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 181,
              "slug": "aniocha-south",
              "name": "Aniocha South",
              "code": "GWK",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 182,
              "slug": "bomadi",
              "name": "Bomadi",
              "code": "BMA",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 183,
              "slug": "burutu",
              "name": "Burutu",
              "code": "BUR",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 184,
              "slug": "ethiope-west",
              "name": "Ethiope West",
              "code": "GRA",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 185,
              "slug": "ethiope-east",
              "name": "Ethiope East",
              "code": "SKL",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 186,
              "slug": "ika-north-east",
              "name": "Ika North East",
              "code": "DNB",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 187,
              "slug": "ika-south",
              "name": "Ika South",
              "code": "AYB",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 188,
              "slug": "isoko-north",
              "name": "Isoko North",
              "code": "DSZ",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 189,
              "slug": "isoko-south",
              "name": "Isoko South",
              "code": "LEH",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 190,
              "slug": "ndokwa-east",
              "name": "Ndokwa East",
              "code": "ABH",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 191,
              "slug": "ndokwa-west",
              "name": "Ndokwa West",
              "code": "KWC",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 192,
              "slug": "okpe",
              "name": "Okpe",
              "code": "KPE",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 193,
              "slug": "oshimili-north",
              "name": "Oshimili North",
              "code": "AKU",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 194,
              "slug": "oshimili-south",
              "name": "Oshimili South",
              "code": "ASB",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 195,
              "slug": "patani",
              "name": "Patani",
              "code": "PTN",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 196,
              "slug": "sapele",
              "name": "Sapele",
              "code": "SAP",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 197,
              "slug": "udu",
              "name": "Udu",
              "code": "ALA",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 198,
              "slug": "ughelli-north",
              "name": "Ughelli North",
              "code": "UGH",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 199,
              "slug": "ughelli-south",
              "name": "Ughelli South",
              "code": "JRT",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 200,
              "slug": "ukwuani",
              "name": "Ukwuani",
              "code": "BKW",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 201,
              "slug": "uvwie",
              "name": "Uvwie",
              "code": "EFR",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 202,
              "slug": "warri-north",
              "name": "Warri North",
              "code": "KLK",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 203,
              "slug": "warri-south",
              "name": "Warri South",
              "code": "WWR",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            },
            {
              "id": 204,
              "slug": "warri-south-west",
              "name": "Warri South West",
              "code": "GBJ",
              "state": "Delta",
              "state_id": 10,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76748,
              "name": "Abraka",
              "latitude": 5.79023,
              "longitude": 6.10473,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 76756,
              "name": "Agbor",
              "latitude": 6.25375,
              "longitude": 6.1942,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 76780,
              "name": "Asaba",
              "latitude": 6.19824,
              "longitude": 6.73187,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 76813,
              "name": "Bomadi",
              "latitude": 5.16073,
              "longitude": 5.92375,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 76820,
              "name": "Burutu",
              "latitude": 5.35328,
              "longitude": 5.50826,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 76996,
              "name": "Kwale",
              "latitude": 5.70773,
              "longitude": 6.43402,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 77047,
              "name": "Obiaruku",
              "latitude": 5.84672,
              "longitude": 6.1529,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 77056,
              "name": "Ogwashi-Uku",
              "latitude": 6.17811,
              "longitude": 6.52461,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 77071,
              "name": "Orerokpe",
              "latitude": 5.63747,
              "longitude": 5.89013,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 77086,
              "name": "Patani",
              "latitude": 5.22885,
              "longitude": 6.19139,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 77099,
              "name": "Sapele",
              "latitude": 5.89405,
              "longitude": 5.67666,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 77123,
              "name": "Ughelli",
              "latitude": 5.48956,
              "longitude": 6.00407,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 77126,
              "name": "Umunede",
              "latitude": 6.26549,
              "longitude": 6.30962,
              "state_id": 316,
              "state_code": "DE"
            },
            {
              "id": 77133,
              "name": "Warri",
              "latitude": 5.51737,
              "longitude": 5.75006,
              "state_id": 316,
              "state_code": "DE"
            }
          ]
        },
        {
          "id": 318,
          "name": "Edo",
          "iso2": "ED",
          "country_code": "NG",
          "latitude": 6.6341831,
          "longitude": 5.9304056,
          "lgas": [
            {
              "id": 218,
              "slug": "akoko-edo",
              "name": "Akoko-Edo",
              "code": "GAR",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 219,
              "slug": "egor",
              "name": "Egor",
              "code": "USL",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 220,
              "slug": "esan-central",
              "name": "Esan Central",
              "code": "RRU",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 221,
              "slug": "esan-north-east",
              "name": "Esan North-East",
              "code": "URM",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 222,
              "slug": "esan-south-east",
              "name": "Esan South-East",
              "code": "UBJ",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 223,
              "slug": "esan-west",
              "name": "Esan West",
              "code": "EKP",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 224,
              "slug": "etsako-west",
              "name": "Etsako West",
              "code": "AUC",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 225,
              "slug": "etsako-central",
              "name": "Etsako Central",
              "code": "FUG",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 226,
              "slug": "etsako-east",
              "name": "Etsako East",
              "code": "AGD",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 227,
              "slug": "igueben",
              "name": "Igueben",
              "code": "GUE",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 228,
              "slug": "ikpoba-okha",
              "name": "Ikpoba Okha",
              "code": "DGE",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 229,
              "slug": "oredo",
              "name": "Oredo",
              "code": "BEN",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 230,
              "slug": "orhionmwon",
              "name": "Orhionmwon",
              "code": "ABD",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 231,
              "slug": "ovia-north-east",
              "name": "Ovia North-East",
              "code": "EKD",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 232,
              "slug": "ovia-south-west",
              "name": "Ovia South-West",
              "code": "GBZ",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 233,
              "slug": "owan-east",
              "name": "Owan East",
              "code": "AFZ",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            },
            {
              "id": 234,
              "slug": "owan-west",
              "name": "Owan West",
              "code": "DWN",
              "state": "Edo",
              "state_id": 12,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76757,
              "name": "Agenebode",
              "latitude": 7.10512,
              "longitude": 6.69381,
              "state_id": 318,
              "state_code": "ED"
            },
            {
              "id": 76782,
              "name": "Auchi",
              "latitude": 7.06756,
              "longitude": 6.2636,
              "state_id": 318,
              "state_code": "ED"
            },
            {
              "id": 76800,
              "name": "Benin City",
              "latitude": 6.33815,
              "longitude": 5.62575,
              "state_id": 318,
              "state_code": "ED"
            },
            {
              "id": 76859,
              "name": "Ekpoma",
              "latitude": 6.743,
              "longitude": 6.14029,
              "state_id": 318,
              "state_code": "ED"
            },
            {
              "id": 76916,
              "name": "Igarra",
              "latitude": 7.29366,
              "longitude": 6.10432,
              "state_id": 318,
              "state_code": "ED"
            },
            {
              "id": 76944,
              "name": "Illushi",
              "latitude": 6.67033,
              "longitude": 6.62907,
              "state_id": 318,
              "state_code": "ED"
            },
            {
              "id": 77104,
              "name": "Siluko",
              "latitude": 6.53589,
              "longitude": 5.16005,
              "state_id": 318,
              "state_code": "ED"
            },
            {
              "id": 77118,
              "name": "Ubiaja",
              "latitude": 6.65581,
              "longitude": 6.38494,
              "state_id": 318,
              "state_code": "ED"
            },
            {
              "id": 77127,
              "name": "Uromi",
              "latitude": 6.7,
              "longitude": 6.33333,
              "state_id": 318,
              "state_code": "ED"
            }
          ]
        },
        {
          "id": 4926,
          "name": "Rivers",
          "iso2": "RI",
          "country_code": "NG",
          "latitude": 5.021342,
          "longitude": 6.4376022,
          "lgas": [
            {
              "id": 642,
              "slug": "abua-odual",
              "name": "Abua/Odual",
              "code": "ABU",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 643,
              "slug": "ahoada-east",
              "name": "Ahoada East",
              "code": "AHD",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 644,
              "slug": "ahoada-west",
              "name": "Ahoada West",
              "code": "KNM",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 645,
              "slug": "akuku-toru",
              "name": "Akuku-Toru",
              "code": "ABM",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 646,
              "slug": "andoni",
              "name": "Andoni",
              "code": "NDN",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 647,
              "slug": "asari-toru",
              "name": "Asari-Toru",
              "code": "BGM",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 648,
              "slug": "bonny",
              "name": "Bonny",
              "code": "BNY",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 649,
              "slug": "degema",
              "name": "Degema",
              "code": "DEG",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 650,
              "slug": "eleme",
              "name": "Eleme",
              "code": "NCH",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 651,
              "slug": "etche",
              "name": "Etche",
              "code": "KHE",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 652,
              "slug": "gokana",
              "name": "Gokana",
              "code": "KPR",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 653,
              "slug": "ikwerre",
              "name": "Ikwerre",
              "code": "SKP",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 654,
              "slug": "khana",
              "name": "Khana",
              "code": "BRR",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 655,
              "slug": "obio-akpor",
              "name": "Obio/Akpor",
              "code": "RUM",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 656,
              "slug": "ogba-egbema-ndoni",
              "name": "Ogba/Egbema/Ndoni",
              "code": "RGM",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 657,
              "slug": "ogu-bolo",
              "name": "Ogu/Bolo",
              "code": "GGU",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 658,
              "slug": "okrika",
              "name": "Okrika",
              "code": "KRK",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 659,
              "slug": "omuma",
              "name": "Omuma",
              "code": "BER",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 660,
              "slug": "opobo-nkoro",
              "name": "Opobo/Nkoro",
              "code": "PBT",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 661,
              "slug": "oyigbo",
              "name": "Oyigbo",
              "code": "AFM",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 662,
              "slug": "port-harcourt",
              "name": "Port Harcourt",
              "code": "PHC",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            },
            {
              "id": 663,
              "slug": "tai",
              "name": "Tai",
              "code": "SKN",
              "state": "Rivers",
              "state_id": 33,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 148541,
              "name": "Abalama",
              "latitude": 4.76305556,
              "longitude": 6.84027778,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148542,
              "name": "Abonnema",
              "latitude": 4.7231169,
              "longitude": 6.7788461,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148543,
              "name": "Ahoada",
              "latitude": 5.08333333,
              "longitude": 6.65,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148544,
              "name": "Bori",
              "latitude": 4.67277778,
              "longitude": 7.37027778,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148545,
              "name": "Buguma",
              "latitude": 4.73333333,
              "longitude": 6.86666667,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148546,
              "name": "Chokocho",
              "latitude": 4.990833,
              "longitude": 7.054444,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148547,
              "name": "Elele",
              "latitude": 5.10184167,
              "longitude": 6.81902222,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148548,
              "name": "Obonoma",
              "latitude": 4.71138889,
              "longitude": 6.79083333,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148549,
              "name": "Omoku",
              "latitude": 5.342,
              "longitude": 6.656,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148550,
              "name": "Onne",
              "latitude": 4.74444444,
              "longitude": 7.03611111,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148551,
              "name": "Opobo",
              "latitude": 4.51138889,
              "longitude": 7.54,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148552,
              "name": "Port Harcourt",
              "latitude": 4.75,
              "longitude": 7.0,
              "state_id": 4926,
              "state_code": "RI"
            },
            {
              "id": 148553,
              "name": "Rumuokoro",
              "latitude": 4.86666667,
              "longitude": 6.98333333,
              "state_id": 4926,
              "state_code": "RI"
            }
          ]
        }
      ]
    },
    {
      "name": "South West",
      "code": "SOUTH_WEST",
      "states": [
        {
          "id": 309,
          "name": "Ekiti",
          "iso2": "EK",
          "country_code": "NG",
          "latitude": 7.7189862,
          "longitude": 5.3109505,
          "lgas": [
            {
              "id": 235,
              "slug": "ado-ekiti",
              "name": "Ado Ekiti",
              "code": "ADk",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 236,
              "slug": "efon",
              "name": "Efon",
              "code": "EFY",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 237,
              "slug": "ekiti-east",
              "name": "Ekiti East",
              "code": "MUE",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 238,
              "slug": "ekiti-south-west",
              "name": "Ekiti South-West",
              "code": "EK",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 239,
              "slug": "ekiti-west",
              "name": "Ekiti West",
              "code": "AMK",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 240,
              "slug": "emure",
              "name": "Emure",
              "code": "EMR",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 241,
              "slug": "gbonyin",
              "name": "Gbonyin",
              "code": "DEA",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 242,
              "slug": "ido-osi",
              "name": "Ido Osi",
              "code": "DEK",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 243,
              "slug": "ijero",
              "name": "Ijero",
              "code": "JER",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 244,
              "slug": "ikere",
              "name": "Ikere",
              "code": "KER",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 245,
              "slug": "ikole",
              "name": "Ikole",
              "code": "RLE",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 246,
              "slug": "ilejemeje",
              "name": "Ilejemeje",
              "code": "YEK",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 247,
              "slug": "irepodun-ifelodun",
              "name": "Irepodun/Ifelodun",
              "code": "GED",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 248,
              "slug": "ise-orun",
              "name": "Ise/Orun",
              "code": "SSE",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 249,
              "slug": "moba",
              "name": "Moba",
              "code": "TUN",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            },
            {
              "id": 250,
              "slug": "oye",
              "name": "Oye",
              "code": "YEE",
              "state": "Ekiti",
              "state_id": 13,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76752,
              "name": "Ado-Ekiti",
              "latitude": 7.62329,
              "longitude": 5.22087,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76777,
              "name": "Aramoko-Ekiti",
              "latitude": 7.70483,
              "longitude": 5.04054,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76853,
              "name": "Efon-Alaaye",
              "latitude": 7.65649,
              "longitude": 4.92235,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76860,
              "name": "Emure-Ekiti",
              "latitude": 7.43636,
              "longitude": 5.45925,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76913,
              "name": "Ifaki",
              "latitude": 7.78942,
              "longitude": 5.24852,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76917,
              "name": "Igbara-Odo",
              "latitude": 7.50251,
              "longitude": 5.06258,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76923,
              "name": "Igede-Ekiti",
              "latitude": 7.6685,
              "longitude": 5.12627,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76930,
              "name": "Ijero-Ekiti",
              "latitude": 7.81514,
              "longitude": 5.06716,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76934,
              "name": "Ikere-Ekiti",
              "latitude": 7.49748,
              "longitude": 5.23041,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76950,
              "name": "Ipoti",
              "latitude": 7.87377,
              "longitude": 5.07691,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 76953,
              "name": "Ise-Ekiti",
              "latitude": 7.46478,
              "longitude": 5.42333,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 77058,
              "name": "Oke Ila",
              "latitude": 7.95,
              "longitude": 4.98333,
              "state_id": 309,
              "state_code": "EK"
            },
            {
              "id": 77066,
              "name": "Omuo-Ekiti",
              "latitude": 7.75833,
              "longitude": 5.72227,
              "state_id": 309,
              "state_code": "EK"
            }
          ]
        },
        {
          "id": 306,
          "name": "Lagos",
          "iso2": "LA",
          "country_code": "NG",
          "latitude": 6.5243793,
          "longitude": 3.3792057,
          "lgas": [
            {
              "id": 484,
              "slug": "agege",
              "name": "Agege",
              "code": "GGE",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 485,
              "slug": "ajeromi-ifelodun",
              "name": "Ajeromi-Ifelodun",
              "code": "AGL",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 486,
              "slug": "alimosho",
              "name": "Alimosho",
              "code": "KTU",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 487,
              "slug": "amuwo-odofin",
              "name": "Amuwo-Odofin",
              "code": "FST",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 488,
              "slug": "apapa",
              "name": "Apapa",
              "code": "APP",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 489,
              "slug": "badagry",
              "name": "Badagry",
              "code": "BDG",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 490,
              "slug": "epe",
              "name": "Epe",
              "code": "EPE",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 491,
              "slug": "eti-osa",
              "name": "Eti Osa",
              "code": "EKY",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 492,
              "slug": "ibeju-lekki",
              "name": "Ibeju-Lekki",
              "code": "AKD",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 493,
              "slug": "ikeja",
              "name": "Ikeja",
              "code": "KJA",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 494,
              "slug": "ikorodu",
              "name": "Ikorodu",
              "code": "KRD",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 495,
              "slug": "kosofe",
              "name": "Kosofe",
              "code": "KSF",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 496,
              "slug": "lagos-island",
              "name": "Lagos Island",
              "code": "AAA",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 497,
              "slug": "lagos-mainland",
              "name": "Lagos Mainland",
              "code": "LND",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 498,
              "slug": "mushin",
              "name": "Mushin",
              "code": "MUS",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 499,
              "slug": "ojo",
              "name": "Ojo",
              "code": "JJJ",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 500,
              "slug": "oshodi-isolo",
              "name": "Oshodi-Isolo",
              "code": "LSD",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            },
            {
              "id": 501,
              "slug": "surulere",
              "name": "Surulere",
              "code": "LSR",
              "state": "Lagos",
              "state_id": 25,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76775,
              "name": "Apapa",
              "latitude": 6.4488,
              "longitude": 3.35901,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 76789,
              "name": "Badagry",
              "latitude": 6.41502,
              "longitude": 2.88132,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 76851,
              "name": "Ebute Ikorodu",
              "latitude": 6.60086,
              "longitude": 3.48818,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 76857,
              "name": "Ejirin",
              "latitude": 6.61423,
              "longitude": 3.90019,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 76864,
              "name": "Epe",
              "latitude": 6.58412,
              "longitude": 3.98336,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 76932,
              "name": "Ikeja",
              "latitude": 6.59651,
              "longitude": 3.34205,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 77002,
              "name": "Lagos",
              "latitude": 6.45407,
              "longitude": 3.39467,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 77020,
              "name": "Makoko",
              "latitude": 6.49611,
              "longitude": 3.38778,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153661,
              "name": "Alimosho",
              "latitude": 6.5889,
              "longitude": 3.2485,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153662,
              "name": "Lagos Island",
              "latitude": 6.4499982,
              "longitude": 3.3999984,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153663,
              "name": "Ikorodu",
              "latitude": 6.61526,
              "longitude": 3.5069,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153664,
              "name": "Isheri-Olofin",
              "latitude": 6.5809203,
              "longitude": 3.2741728,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153665,
              "name": "Agege",
              "latitude": 6.6152236,
              "longitude": 3.300297,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153666,
              "name": "Eti-Osa",
              "latitude": 6.468124,
              "longitude": 3.3709378,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153667,
              "name": "Ojo",
              "latitude": 6.4620213,
              "longitude": 3.0796915,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153668,
              "name": "Mushin",
              "latitude": 6.5356324,
              "longitude": 3.3302253,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153669,
              "name": "Surulere",
              "latitude": 6.4900983,
              "longitude": 3.3025143,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153670,
              "name": "Oshodi-Isolo",
              "latitude": 6.5365483,
              "longitude": 3.2755143,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153671,
              "name": "Ifako-Ijaiye",
              "latitude": 6.6830972,
              "longitude": 3.2207917,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153672,
              "name": "Amuwo-Odofin",
              "latitude": 6.4467434,
              "longitude": 3.196826,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153673,
              "name": "Lekki",
              "latitude": 6.5114813,
              "longitude": 3.4445381,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153674,
              "name": "Ibeju-Lekki",
              "latitude": 6.4576436,
              "longitude": 3.623244,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153675,
              "name": "Shomolu",
              "latitude": 6.5375955,
              "longitude": 3.3650645,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153676,
              "name": "Victoria Island",
              "latitude": 6.429984,
              "longitude": 3.4022449,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153677,
              "name": "Bariga",
              "latitude": 6.5393123,
              "longitude": 3.3762706,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153678,
              "name": "Yaba",
              "latitude": 6.5059457,
              "longitude": 3.3601286,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153679,
              "name": "Ijora",
              "latitude": 6.4633045,
              "longitude": 3.3406241,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153680,
              "name": "Festac",
              "latitude": 6.4717833,
              "longitude": 3.2649387,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153681,
              "name": "Igando",
              "latitude": 6.5513239,
              "longitude": 3.2218113,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153682,
              "name": "Idimu",
              "latitude": 6.5833798,
              "longitude": 3.2044278,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153683,
              "name": "Ipaja",
              "latitude": 6.609832,
              "longitude": 3.2229994,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153684,
              "name": "Ogba",
              "latitude": 6.6230624,
              "longitude": 3.3341836,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153685,
              "name": "Ojota",
              "latitude": 6.5851656,
              "longitude": 3.3709254,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153686,
              "name": "Ebute Metta",
              "latitude": 6.4843759,
              "longitude": 3.3759168,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153687,
              "name": "Abule Egba",
              "latitude": 6.6507441,
              "longitude": 3.2655451,
              "state_id": 306,
              "state_code": "LA"
            },
            {
              "id": 153688,
              "name": "Ojodu Berger",
              "latitude": 6.6454523,
              "longitude": 3.3663973,
              "state_id": 306,
              "state_code": "LA"
            }
          ]
        },
        {
          "id": 323,
          "name": "Ogun",
          "iso2": "OG",
          "country_code": "NG",
          "latitude": 6.9979747,
          "longitude": 3.4737378,
          "lgas": [
            {
              "id": 537,
              "slug": "abeokuta-north",
              "name": "Abeokuta North",
              "code": "AKM",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 538,
              "slug": "abeokuta-south",
              "name": "Abeokuta South",
              "code": "AAB",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 539,
              "slug": "ado-odo-ota",
              "name": "Ado-Odo/Ota",
              "code": "OTA",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 540,
              "slug": "ewekoro",
              "name": "Ewekoro",
              "code": "TRE",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 541,
              "slug": "ifo",
              "name": "Ifo",
              "code": "FFF",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 542,
              "slug": "ijebu-east",
              "name": "Ijebu East",
              "code": "GBE",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 543,
              "slug": "ijebu-north",
              "name": "Ijebu North",
              "code": "JGB",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 544,
              "slug": "ijebu-north-east",
              "name": "Ijebu North East",
              "code": "TTN",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 545,
              "slug": "ijebu-ode",
              "name": "Ijebu Ode",
              "code": "JBD",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 546,
              "slug": "ikenne",
              "name": "Ikenne",
              "code": "KNN",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 547,
              "slug": "imeko-afon",
              "name": "Imeko Afon",
              "code": "MEK",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 548,
              "slug": "ipokia",
              "name": "Ipokia",
              "code": "PKA",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 549,
              "slug": "obafemi-owode",
              "name": "Obafemi Owode",
              "code": "WDE",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 550,
              "slug": "odeda",
              "name": "Odeda",
              "code": "DED",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 551,
              "slug": "odogbolu",
              "name": "Odogbolu",
              "code": "DGB",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            },
            {
              "id": 552,
              "slug": "remo-north",
              "name": "Remo North",
              "code": "SRA",
              "state": "Ogun",
              "state_id": 28,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76746,
              "name": "Abeokuta",
              "latitude": 7.15571,
              "longitude": 3.34509,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76751,
              "name": "Ado Odo",
              "latitude": 6.6,
              "longitude": 2.93333,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76912,
              "name": "Idi Iroko",
              "latitude": 6.63333,
              "longitude": 2.73333,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76914,
              "name": "Ifo",
              "latitude": 6.81491,
              "longitude": 3.19518,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76926,
              "name": "Ijebu-Ife",
              "latitude": 6.77837,
              "longitude": 4.03386,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76927,
              "name": "Ijebu-Igbo",
              "latitude": 6.97198,
              "longitude": 3.99938,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76929,
              "name": "Ijebu-Ode",
              "latitude": 6.81944,
              "longitude": 3.91731,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76940,
              "name": "Ilaro",
              "latitude": 6.88901,
              "longitude": 3.01416,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76947,
              "name": "Imeko",
              "latitude": 7.44888,
              "longitude": 2.84289,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76949,
              "name": "Iperu",
              "latitude": 6.91002,
              "longitude": 3.66557,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 76952,
              "name": "Isara",
              "latitude": 6.99345,
              "longitude": 3.68148,
              "state_id": 323,
              "state_code": "OG"
            },
            {
              "id": 77080,
              "name": "Owode",
              "latitude": 6.94851,
              "longitude": 3.50561,
              "state_id": 323,
              "state_code": "OG"
            }
          ]
        },
        {
          "id": 321,
          "name": "Ondo",
          "iso2": "ON",
          "country_code": "NG",
          "latitude": 6.9148682,
          "longitude": 5.1478144,
          "lgas": [
            {
              "id": 553,
              "slug": "akoko-north-east",
              "name": "Akoko North-East",
              "code": "KAK",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 554,
              "slug": "akoko-north-west",
              "name": "Akoko North-West",
              "code": "ANG",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 555,
              "slug": "akoko-south-east",
              "name": "Akoko South-East",
              "code": "KAA",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 556,
              "slug": "akoko-south-west",
              "name": "Akoko South-West",
              "code": "SUA",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 557,
              "slug": "akure-north",
              "name": "Akure North",
              "code": "JTA",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 558,
              "slug": "akure-south",
              "name": "Akure South",
              "code": "AKR",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 559,
              "slug": "ese-odo",
              "name": "Ese Odo",
              "code": "GKB",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 560,
              "slug": "idanre",
              "name": "Idanre",
              "code": "WEN",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 561,
              "slug": "ifedore",
              "name": "Ifedore",
              "code": "FGB",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 562,
              "slug": "ilaje",
              "name": "Ilaje",
              "code": "LRG",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 563,
              "slug": "irele",
              "name": "Irele",
              "code": "REL",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 564,
              "slug": "odigbo",
              "name": "Odigbo",
              "code": "REE",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 565,
              "slug": "okitipupa",
              "name": "Okitipupa",
              "code": "KTP",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 566,
              "slug": "ondo-east",
              "name": "Ondo East",
              "code": "BDR",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 567,
              "slug": "ondo-west",
              "name": "Ondo West",
              "code": "NND",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 568,
              "slug": "ose",
              "name": "Ose",
              "code": "FFN",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            },
            {
              "id": 569,
              "slug": "owo",
              "name": "Owo",
              "code": "WWW",
              "state": "Ondo",
              "state_id": 29,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76755,
              "name": "Agbabu",
              "latitude": 6.58862,
              "longitude": 4.8343,
              "state_id": 321,
              "state_code": "ON"
            },
            {
              "id": 76765,
              "name": "Akure",
              "latitude": 7.25256,
              "longitude": 5.19312,
              "state_id": 321,
              "state_code": "ON"
            },
            {
              "id": 76911,
              "name": "Idanre",
              "latitude": 7.1127,
              "longitude": 5.1159,
              "state_id": 321,
              "state_code": "ON"
            },
            {
              "id": 76915,
              "name": "Ifon",
              "latitude": 6.92973,
              "longitude": 5.77368,
              "state_id": 321,
              "state_code": "ON"
            },
            {
              "id": 76939,
              "name": "Ilare",
              "latitude": 7.35067,
              "longitude": 5.11333,
              "state_id": 321,
              "state_code": "ON"
            },
            {
              "id": 77050,
              "name": "Ode",
              "latitude": 7.7899,
              "longitude": 5.7117,
              "state_id": 321,
              "state_code": "ON"
            },
            {
              "id": 77067,
              "name": "Ondo",
              "latitude": 7.09316,
              "longitude": 4.83528,
              "state_id": 321,
              "state_code": "ON"
            },
            {
              "id": 77070,
              "name": "Ore",
              "latitude": 6.74716,
              "longitude": 4.8761,
              "state_id": 321,
              "state_code": "ON"
            },
            {
              "id": 77079,
              "name": "Owo",
              "latitude": 7.1962,
              "longitude": 5.58681,
              "state_id": 321,
              "state_code": "ON"
            }
          ]
        },
        {
          "id": 322,
          "name": "Osun",
          "iso2": "OS",
          "country_code": "NG",
          "latitude": 7.5628964,
          "longitude": 4.5199593,
          "lgas": [
            {
              "id": 570,
              "slug": "boluwaduro",
              "name": "Boluwaduro",
              "code": "TAN",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 571,
              "slug": "boripe",
              "name": "Boripe",
              "code": "RGB",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 572,
              "slug": "ede-north",
              "name": "Ede North",
              "code": "EDT",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 573,
              "slug": "ede-south",
              "name": "Ede South",
              "code": "EDE",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 574,
              "slug": "egbedore",
              "name": "Egbedore",
              "code": "AAW",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 575,
              "slug": "ejigbo",
              "name": "Ejigbo",
              "code": "EJG",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 576,
              "slug": "ife-central",
              "name": "Ife Central",
              "code": "FFE",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 577,
              "slug": "ife-east",
              "name": "Ife East",
              "code": "FEE",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 578,
              "slug": "ife-north",
              "name": "Ife North",
              "code": "PMD",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 579,
              "slug": "ife-south",
              "name": "Ife South",
              "code": "FTD",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 580,
              "slug": "ifedayo",
              "name": "Ifedayo",
              "code": "FDY",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 581,
              "slug": "ifelodun",
              "name": "Ifelodun",
              "code": "SHA",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 582,
              "slug": "ila",
              "name": "Ila",
              "code": "LRG",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 583,
              "slug": "ilesa-east",
              "name": "Ilesa East",
              "code": "LES",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 584,
              "slug": "ilesa-west",
              "name": "Ilesa West",
              "code": "LEW",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 585,
              "slug": "irepodun",
              "name": "Irepodun",
              "code": "MUN",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 586,
              "slug": "irewole",
              "name": "Irewole",
              "code": "KRE",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 587,
              "slug": "isokan",
              "name": "Isokan",
              "code": "AMP",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 588,
              "slug": "iwo",
              "name": "Iwo",
              "code": "WWD",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 589,
              "slug": "obokun",
              "name": "Obokun",
              "code": "BKN",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 590,
              "slug": "odo-otin",
              "name": "Odo Otin",
              "code": "DTN",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 591,
              "slug": "ola-oluwa",
              "name": "Ola Oluwa",
              "code": "BDS",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 592,
              "slug": "olorunda",
              "name": "Olorunda",
              "code": "GNN",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 593,
              "slug": "oriade",
              "name": "Oriade",
              "code": "JJS",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 594,
              "slug": "orolu",
              "name": "Orolu",
              "code": "FNN",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            },
            {
              "id": 595,
              "slug": "osogbo",
              "name": "Osogbo",
              "code": "SGB",
              "state": "Osun",
              "state_id": 30,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76776,
              "name": "Apomu",
              "latitude": 7.35156,
              "longitude": 4.18335,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76856,
              "name": "Ejigbo",
              "latitude": 7.90292,
              "longitude": 4.31419,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76881,
              "name": "Gbongan",
              "latitude": 7.47734,
              "longitude": 4.35351,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76928,
              "name": "Ijebu-Jesa",
              "latitude": 7.68287,
              "longitude": 4.81769,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76935,
              "name": "Ikire",
              "latitude": 7.36983,
              "longitude": 4.1863,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76936,
              "name": "Ikirun",
              "latitude": 7.91283,
              "longitude": 4.66741,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76938,
              "name": "Ila Orangun",
              "latitude": 8.01714,
              "longitude": 4.90421,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76941,
              "name": "Ile-Ife",
              "latitude": 7.4824,
              "longitude": 4.56032,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76942,
              "name": "Ilesa",
              "latitude": 7.62789,
              "longitude": 4.74161,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76945,
              "name": "Ilobu",
              "latitude": 7.84036,
              "longitude": 4.48557,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76948,
              "name": "Inisa",
              "latitude": 7.85,
              "longitude": 4.33333,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 76956,
              "name": "Iwo",
              "latitude": 7.63527,
              "longitude": 4.18156,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 77032,
              "name": "Modakeke",
              "latitude": 7.38299,
              "longitude": 4.26031,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 77059,
              "name": "Oke Mesi",
              "latitude": 7.81667,
              "longitude": 4.91667,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 77064,
              "name": "Olupona",
              "latitude": 7.6,
              "longitude": 4.18333,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 77075,
              "name": "Osogbo",
              "latitude": 7.77104,
              "longitude": 4.55698,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 77076,
              "name": "Otan Ayegbaju",
              "latitude": 7.94783,
              "longitude": 4.78836,
              "state_id": 322,
              "state_code": "OS"
            },
            {
              "id": 77081,
              "name": "Oyan",
              "latitude": 8.05,
              "longitude": 4.76667,
              "state_id": 322,
              "state_code": "OS"
            }
          ]
        },
        {
          "id": 296,
          "name": "Oyo",
          "iso2": "OY",
          "country_code": "NG",
          "latitude": 8.1573809,
          "longitude": 3.6146534,
          "lgas": [
            {
              "id": 596,
              "slug": "afijio",
              "name": "Afijio",
              "code": "JBL",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 597,
              "slug": "akinyele",
              "name": "Akinyele",
              "code": "MNY",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 598,
              "slug": "atiba",
              "name": "Atiba",
              "code": "FMT",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 599,
              "slug": "atisbo",
              "name": "Atisbo",
              "code": "TDE",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 600,
              "slug": "egbeda",
              "name": "Egbeda",
              "code": "EGB",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 601,
              "slug": "ibadan-north",
              "name": "Ibadan North",
              "code": "BDJ",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 602,
              "slug": "ibadan-north-east",
              "name": "Ibadan North-East",
              "code": "AGG",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 603,
              "slug": "ibadan-north-west",
              "name": "Ibadan North-West",
              "code": "MRK",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 604,
              "slug": "ibadan-south-west",
              "name": "Ibadan South-West",
              "code": "LUY",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 605,
              "slug": "ibadan-south-east",
              "name": "Ibadan South-East",
              "code": "MAP",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 606,
              "slug": "ibarapa-central",
              "name": "Ibarapa Central",
              "code": "RUW",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 607,
              "slug": "ibarapa-east",
              "name": "Ibarapa East",
              "code": "AYT",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 608,
              "slug": "ibarapa-north",
              "name": "Ibarapa North",
              "code": "IRP",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 609,
              "slug": "ido",
              "name": "Ido",
              "code": "DDA",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 610,
              "slug": "irepo",
              "name": "Irepo",
              "code": "KSH",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 611,
              "slug": "iseyin",
              "name": "Iseyin",
              "code": "SEY",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 612,
              "slug": "itesiwaju",
              "name": "Itesiwaju",
              "code": "TUT",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 613,
              "slug": "iwajowa",
              "name": "Iwajowa",
              "code": "WEL",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 614,
              "slug": "kajola",
              "name": "Kajola",
              "code": "KEH",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 615,
              "slug": "lagelu",
              "name": "Lagelu",
              "code": "YNF",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 616,
              "slug": "ogo-oluwa",
              "name": "Ogo Oluwa",
              "code": "AJW",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 617,
              "slug": "olorunsogo",
              "name": "Olorunsogo",
              "code": "GBY",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 618,
              "slug": "oluyole",
              "name": "Oluyole",
              "code": "LUY",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 619,
              "slug": "ona-ara",
              "name": "Ona Ara",
              "code": "AKN",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 620,
              "slug": "orelope",
              "name": "Orelope",
              "code": "GBH",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 621,
              "slug": "ori-ire",
              "name": "Ori Ire",
              "code": "KKY",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 622,
              "slug": "oyo-east",
              "name": "Oyo East",
              "code": "YYY",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 623,
              "slug": "oyo-west",
              "name": "Oyo West",
              "code": "JND",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 624,
              "slug": "saki-east",
              "name": "Saki East",
              "code": "GMD",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 625,
              "slug": "saki-west",
              "name": "Saki West",
              "code": "SHK",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            },
            {
              "id": 626,
              "slug": "surulere",
              "name": "Surulere",
              "code": "LSR",
              "state": "Oyo",
              "state_id": 31,
              "cities": []
            }
          ],
          "cities": [
            {
              "id": 76758,
              "name": "Ago Are",
              "latitude": 8.5,
              "longitude": 3.41667,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 76766,
              "name": "Alapa",
              "latitude": 8.61667,
              "longitude": 4.38333,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 76868,
              "name": "Fiditi",
              "latitude": 7.71361,
              "longitude": 3.91722,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 76906,
              "name": "Ibadan",
              "latitude": 7.37756,
              "longitude": 3.90591,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 76918,
              "name": "Igbeti",
              "latitude": 8.74921,
              "longitude": 4.13113,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 76919,
              "name": "Igbo-Ora",
              "latitude": 7.43383,
              "longitude": 3.28788,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 76921,
              "name": "Igboho",
              "latitude": 8.83784,
              "longitude": 3.75628,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 76984,
              "name": "Kisi",
              "latitude": 9.08297,
              "longitude": 3.85196,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 77004,
              "name": "Lalupon",
              "latitude": 7.46791,
              "longitude": 4.06594,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 77053,
              "name": "Ogbomoso",
              "latitude": 8.13373,
              "longitude": 4.24014,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 77060,
              "name": "Okeho",
              "latitude": 8.03386,
              "longitude": 3.34759,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 77072,
              "name": "Orita Eruwa",
              "latitude": 7.55,
              "longitude": 3.43333,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 77082,
              "name": "Oyo",
              "latitude": 7.85257,
              "longitude": 3.93125,
              "state_id": 296,
              "state_code": "OY"
            },
            {
              "id": 77096,
              "name": "Saki",
              "latitude": 8.66762,
              "longitude": 3.39393,
              "state_id": 296,
              "state_code": "OY"
            }
          ]
        }
      ]
    }
  ],
  "fetched_at": "2025-11-22T23:02:08.522408+00:00"
}
$geo$::jsonb
);

WITH dataset AS (
    SELECT payload FROM geo_reference_datasets
    WHERE version = 'legacy-ce08ef1f-2025-11-22'
)
INSERT INTO geo_regions (id, name, code, dataset_version)
SELECT
    region_ordinality::smallint,
    region ->> 'name',
    region ->> 'code',
    'legacy-ce08ef1f-2025-11-22'
FROM dataset,
LATERAL jsonb_array_elements(payload -> 'regions')
    WITH ORDINALITY AS regions(region, region_ordinality);

WITH dataset AS (
    SELECT payload FROM geo_reference_datasets
    WHERE version = 'legacy-ce08ef1f-2025-11-22'
), expanded AS (
    SELECT
        (state ->> 'id')::integer AS id,
        region_ordinality::smallint AS region_id,
        state ->> 'name' AS name,
        state ->> 'iso2' AS iso2,
        state ->> 'country_code' AS country_code,
        (state ->> 'latitude')::numeric AS latitude,
        (state ->> 'longitude')::numeric AS longitude,
        region_ordinality * 1000 + state_ordinality AS source_order
    FROM dataset,
    LATERAL jsonb_array_elements(payload -> 'regions')
        WITH ORDINALITY AS regions(region, region_ordinality),
    LATERAL jsonb_array_elements(region -> 'states')
        WITH ORDINALITY AS states(state, state_ordinality)
), effective AS (
    SELECT DISTINCT ON (id)
        id, region_id, name, iso2, country_code, latitude, longitude, source_order
    FROM expanded
    ORDER BY id, source_order DESC
)
INSERT INTO geo_states (
    id, region_id, name, iso2, country_code, latitude, longitude, dataset_version
)
SELECT
    id, region_id, name, iso2, country_code, latitude, longitude,
    'legacy-ce08ef1f-2025-11-22'
FROM effective
ORDER BY source_order;

WITH dataset AS (
    SELECT payload FROM geo_reference_datasets
    WHERE version = 'legacy-ce08ef1f-2025-11-22'
), expanded AS (
    SELECT
        (lga ->> 'id')::integer AS id,
        (state ->> 'id')::integer AS state_id,
        lga ->> 'name' AS name,
        lga ->> 'slug' AS slug,
        lga ->> 'code' AS code,
        lga ->> 'state' AS state_name,
        region_ordinality * 1000000 + state_ordinality * 1000 + lga_ordinality AS source_order
    FROM dataset,
    LATERAL jsonb_array_elements(payload -> 'regions')
        WITH ORDINALITY AS regions(region, region_ordinality),
    LATERAL jsonb_array_elements(region -> 'states')
        WITH ORDINALITY AS states(state, state_ordinality),
    LATERAL jsonb_array_elements(state -> 'lgas')
        WITH ORDINALITY AS lgas(lga, lga_ordinality)
), effective AS (
    SELECT DISTINCT ON (id)
        id, state_id, name, slug, code, state_name, source_order
    FROM expanded
    ORDER BY id, source_order DESC
)
INSERT INTO geo_lgas (
    id, state_id, name, slug, code, state_name, dataset_version
)
SELECT
    id, state_id, name, slug, code, state_name,
    'legacy-ce08ef1f-2025-11-22'
FROM effective
ORDER BY source_order;

WITH dataset AS (
    SELECT payload FROM geo_reference_datasets
    WHERE version = 'legacy-ce08ef1f-2025-11-22'
), expanded AS (
    SELECT
        (city ->> 'id')::integer AS id,
        (state ->> 'id')::integer AS state_id,
        city ->> 'name' AS name,
        (city ->> 'latitude')::numeric AS latitude,
        (city ->> 'longitude')::numeric AS longitude,
        region_ordinality * 1000000 + state_ordinality * 1000 + city_ordinality AS source_order
    FROM dataset,
    LATERAL jsonb_array_elements(payload -> 'regions')
        WITH ORDINALITY AS regions(region, region_ordinality),
    LATERAL jsonb_array_elements(region -> 'states')
        WITH ORDINALITY AS states(state, state_ordinality),
    LATERAL jsonb_array_elements(state -> 'cities')
        WITH ORDINALITY AS cities(city, city_ordinality)
), effective AS (
    SELECT DISTINCT ON (id)
        id, state_id, name, latitude, longitude, source_order
    FROM expanded
    ORDER BY id, source_order DESC
)
INSERT INTO geo_cities (
    id, lga_id, state_id, name, latitude, longitude, dataset_version
)
SELECT
    id, NULL, state_id, name, latitude, longitude,
    'legacy-ce08ef1f-2025-11-22'
FROM effective
ORDER BY source_order;

DO $integrity$
BEGIN
    IF (SELECT count(*) FROM geo_regions) <> 6 THEN
        RAISE EXCEPTION 'D20 seed expected 6 effective regions';
    END IF;
    IF (SELECT count(*) FROM geo_states) <> 36 THEN
        RAISE EXCEPTION 'D20 seed expected 36 effective states/FCT rows';
    END IF;
    IF (SELECT count(*) FROM geo_lgas) <> 721 THEN
        RAISE EXCEPTION 'D20 seed expected 721 effective LGA rows';
    END IF;
    IF (SELECT count(*) FROM geo_cities) <> 461 THEN
        RAISE EXCEPTION 'D20 seed expected 461 effective city rows';
    END IF;
END
$integrity$;
