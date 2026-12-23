alter table users add column if not exists discoverable boolean not null default false;
alter table users add column if not exists firebase_uid text;
create unique index if not exists users_firebase_uid_idx on users (firebase_uid);

create table if not exists direct_contacts (
  id uuid primary key default gen_random_uuid(),
  user_low uuid not null references users(id) on delete cascade,
  user_high uuid not null references users(id) on delete cascade,
  requested_by uuid not null,
  status text not null default 'pending',
  updated_at timestamptz not null default now(),
  unique (user_low, user_high),
  check (user_low < user_high),
  check (requested_by in (user_low, user_high)),
  check (status in ('pending', 'accepted', 'declined'))
);
create index if not exists direct_contacts_low_page_idx on direct_contacts(user_low, id) where status <> 'declined';
create index if not exists direct_contacts_high_page_idx on direct_contacts(user_high, id) where status <> 'declined';
alter table direct_contacts enable row level security;

create table if not exists presence_leases (
  user_id uuid not null references users(id) on delete cascade,
  device_id uuid not null,
  last_seen_at timestamptz not null default now(),
  primary key (user_id, device_id)
);
create index if not exists presence_leases_expiry_idx on presence_leases(last_seen_at);
alter table presence_leases enable row level security;
