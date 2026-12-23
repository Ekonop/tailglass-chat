type Row = Record<string, unknown>;
type SqlQuery = (strings: TemplateStringsArray, ...values: unknown[]) => Promise<Row[]>;

export interface DirectoryUser {
  id: string;
  username: string;
}

export interface DirectContact {
  id: string;
  peer: DirectoryUser;
  state: "incoming" | "outgoing" | "accepted" | "declined";
  updatedAt: string;
}

export const CONTACT_PAGE_SIZE = 50;

function toContact(row: Row, actorId: string): DirectContact {
  const state = row.status === "pending"
    ? row.requested_by === actorId ? "outgoing" : "incoming"
    : row.status === "accepted" ? "accepted" : "declined";
  return {
    id: String(row.id),
    peer: { id: String(row.peer_id), username: String(row.handle) },
    state,
    updatedAt: new Date(row.updated_at as string | Date).toISOString(),
  };
}

export class ContactStore {
  private readonly sql: SqlQuery;

  constructor(sql: SqlQuery) {
    this.sql = sql;
  }

  async discoverability(actorId: string): Promise<boolean | null> {
    const rows = await this.sql`select discoverable from users where id = ${actorId}::uuid`;
    return rows[0] ? rows[0].discoverable === true : null;
  }

  async setDiscoverability(actorId: string, discoverable: boolean): Promise<boolean> {
    const rows = await this.sql`
      update users set discoverable = ${discoverable}
      where id = ${actorId}::uuid
      returning id
    `;
    return rows.length === 1;
  }

  async lookup(actorId: string, username: string): Promise<DirectoryUser | null> {
    const rows = await this.sql`
      select id, handle from users
      where handle = ${username} and discoverable and id <> ${actorId}::uuid
    `;
    return rows[0] ? { id: String(rows[0].id), username: String(rows[0].handle) } : null;
  }

  async list(actorId: string, after: string | null): Promise<DirectContact[]> {
    const rows = await this.sql`
      select contact.id, contact.status, contact.requested_by, contact.updated_at,
             peer.id as peer_id, peer.handle
      from direct_contacts contact
      join users peer
        on peer.id = case when contact.user_low = ${actorId}::uuid
                          then contact.user_high else contact.user_low end
      where ${actorId}::uuid in (contact.user_low, contact.user_high)
        and contact.status <> 'declined'
        and (${after}::uuid is null or contact.id > ${after}::uuid)
      order by contact.id
      limit ${CONTACT_PAGE_SIZE + 1}
    `;
    return rows.map((row) => toContact(row, actorId));
  }

  async request(actorId: string, peerId: string): Promise<DirectContact | null> {
    // A canonical pair makes retries and cross-requests converge on one conversation.
    // The second requester still sees an incoming request and must explicitly accept it.
    const rows = await this.sql`
      with requested as (
        insert into direct_contacts (user_low, user_high, requested_by)
        select least(actor.id, peer.id), greatest(actor.id, peer.id), actor.id
        from users actor cross join users peer
        where actor.id = ${actorId}::uuid and peer.id = ${peerId}::uuid
          and actor.id <> peer.id
          and (peer.discoverable or exists (
            select 1 from direct_contacts existing
            where existing.user_low = least(actor.id, peer.id)
              and existing.user_high = greatest(actor.id, peer.id)
              and existing.status <> 'declined'
          ))
        on conflict (user_low, user_high) do update set status = direct_contacts.status
          where direct_contacts.status <> 'declined'
        returning id, status, requested_by, updated_at
      )
      select requested.*, peer.id as peer_id, peer.handle
      from requested join users peer on peer.id = ${peerId}::uuid
    `;
    return rows[0] ? toContact(rows[0], actorId) : null;
  }

  async respond(
    actorId: string,
    contactId: string,
    status: "accepted" | "declined",
  ): Promise<DirectContact | null> {
    const rows = await this.sql`
      with responded as (
        update direct_contacts
        set status = ${status},
            updated_at = case when status = 'pending' then now() else updated_at end
        where id = ${contactId}::uuid
          and ${actorId}::uuid in (user_low, user_high)
          and requested_by <> ${actorId}::uuid
          and status in ('pending', ${status})
        returning id, status, requested_by, updated_at
      )
      select responded.*, peer.id as peer_id, peer.handle
      from responded join users peer on peer.id = responded.requested_by
    `;
    return rows[0] ? toContact(rows[0], actorId) : null;
  }
}

export async function openContactStore(databaseUrl: string): Promise<ContactStore> {
  const { neon } = await import("@neondatabase/serverless");
  const sql = neon(databaseUrl);
  return new ContactStore(async (strings, ...values) => sql(strings, ...values));
}
