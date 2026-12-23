SET lock_timeout = '5s';

ALTER TABLE messages
    VALIDATE CONSTRAINT messages_kind_check;
