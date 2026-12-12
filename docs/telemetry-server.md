# Set up the telemetry receiver

Use the [Cloudflare dashboard](https://dash.cloudflare.com/) on the Free plan.
The project needs one Worker and one D1 database. The supplied
[`workers.dev` address](https://developers.cloudflare.com/workers/configuration/routing/workers-dev/)
works without buying a domain.

## Create the database and Worker

1. Under **Storage & databases → D1 SQL Database**, choose **Create Database**. Name it
   `coldplate-telemetry` and choose **Create**.
2. Open the database's **Console**. Paste [schema.sql](../tools/telemetry/schema.sql)
   and run it. This creates the `weekly` table.
3. In **Workers & Pages**, choose **Create application → Start with Hello World**.
   Choose a `workers.dev` subdomain if asked. Name the Worker
   `coldplate-telemetry` and deploy it.
4. In the Worker, choose **Bindings → Add binding → D1 database**.
   Set the variable name to **DB**. Select the database from step 1 and save.
5. Under **Settings → Observability**, turn off [Workers Logs](https://developers.cloudflare.com/workers/observability/logs/workers-logs/) and traces.
   Leave log exports off. The Worker needs no secrets.
6. Choose **Edit code**. Replace the example with [worker.js](../tools/telemetry/worker.js)
   and deploy. Copy the public HTTPS address from the Worker overview.

If you deploy from the dashboard, dismiss the Wrangler reminders.
The two tabs show the same settings in [different file formats](https://developers.cloudflare.com/workers/wrangler/configuration/).
If you later deploy with Wrangler, include the D1 binding and
`observability.enabled = false` in its configuration.

## Check it before enabling reports

Set `worker` to the address, without a trailing slash. This example checks
the format and database connection without changing the counts.

```sh
worker=https://coldplate-telemetry.YOUR-SUBDOMAIN.workers.dev
curl -i -H 'Content-Type: application/json' --data-binary @- "$worker/v1/check" <<'JSON'
{"models":["OCTO"],"distro":"fedora","distro_version":"45","desktop":"KDE Plasma","desktop_version":"6.8.4","kernel":"6.19.5","coldplate":"0.6.0","package":"flatpak","session":"wayland"}
JSON
```

| Reply | Meaning |
|---|---|
| 204 | Ready |
| 400 | Check the field names, model names and versions |
| 404 or 405 | Check the address, path and POST method |
| 413 or 415 | Send at most 1,024 bytes of uncompressed JSON |
| 503 | Check the DB binding, table and D1 limits |

## Connect Coldplate

Check that users can read the [notice](telemetry.md) and opt out before
launch. Check the rules for default-on reporting where you distribute
Coldplate. The [UK guidance on statistics](https://ico.org.uk/for-organisations/direct-marketing-and-privacy-and-electronic-communications/guidance-on-the-use-of-storage-and-access-technologies/what-are-the-exceptions/)
explains when an exception to consent may apply.

Set `HOST` in [telemetry.rs](../crates/coldplate-ipc/src/telemetry.rs) to
the hostname alone. Omit `https://` and the path. For example, replace
`YOUR-SUBDOMAIN` below with your own.

```rust
pub const HOST: &str = "coldplate-telemetry.YOUR-SUBDOMAIN.workers.dev";
```

Rebuild the service, window and command-line tool together.

```sh
tools/dev cargo build --locked -p coldplate-engine -p coldplate-ui -p coldplatectl
```

An empty string disables collection and sending. Existing binaries keep
their original destination. To stop accepting all reports, disable the
Worker's public route.

## Read the totals

Run this in the private D1 console. Weeks start on Monday in UTC.

```sql
SELECT week, category, name, version, reports
FROM weekly
WHERE week = (SELECT max(week) FROM weekly)
ORDER BY category, reports DESC, name, version;
```

For weekly report totals, count one package per report.

```sql
SELECT week, sum(reports) AS reports
FROM weekly WHERE category = 'package'
GROUP BY week ORDER BY week DESC;
```

A report can count towards several hardware models. The separate counts
cannot show which desktop went with which device. There is no public results page.
Anyone can submit a valid report. Treat counts as estimates.

The Free plan allows [100,000 Worker requests](https://developers.cloudflare.com/workers/platform/pricing/)
and [100,000 D1 row writes](https://developers.cloudflare.com/d1/platform/pricing/) per day.
Each report updates six rows plus one per model, or one for no models.
When adding a name, update the Worker's lists before releasing the client.
Keep the [user notice](telemetry.md) in step.
