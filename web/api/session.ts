// Confirm the Tailglass account behind a session during desktop sign-in.
import { getHeader, type Req, type Res } from "./_lib/http.ts";
import { extractBearerToken, verifyJwt } from "./_lib/jwt.ts";

export default function handler(req: Req, res: Res) {
  res.setHeader("Cache-Control", "no-store");
  if (req.method !== "GET") {
    res.status(405).json({ error: "method_not_allowed" });
    return;
  }
  const token = extractBearerToken(getHeader(req, "authorization"));
  const claims = verifyJwt(token ?? undefined, process.env.JWT_SECRET ?? "");
  if (!claims) {
    res.status(401).json({ error: "unauthorized" });
    return;
  }
  res.status(200).json({ handle: claims.handle });
}
