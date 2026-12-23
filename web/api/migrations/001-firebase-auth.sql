alter table users add column if not exists firebase_uid text;

create unique index if not exists users_firebase_uid_idx on users (firebase_uid);
