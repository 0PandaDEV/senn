use serde_json::{Map, Value, json};

pub fn parse(proxy: &str, line: &str) -> Option<Map<String, Value>> {
    let line = line.trim();
    let entry = if line.starts_with('{') {
        let data: Value = serde_json::from_str(line).ok()?;
        match proxy {
            "traefik" => traefik_json(&data),
            _ => caddy_json(&data),
        }
    } else {
        common(proxy, line)
    }?;
    Some(entry.fields())
}

struct Entry {
    method: String,
    path: String,
    vhost: String,
    client: String,
    status: u64,
    bytes: u64,
    duration: Option<f64>,
    agent: String,
}

impl Entry {
    fn fields(self) -> Map<String, Value> {
        let mut out = Map::new();
        let path = self.path.split(['?', '#']).next().unwrap_or_default();
        out.insert("kind".into(), json!("http"));
        out.insert("method".into(), json!(self.method));
        out.insert("path".into(), json!(path));
        out.insert("vhost".into(), json!(self.vhost));
        out.insert("client".into(), json!(self.client));
        out.insert("status".into(), json!(self.status.to_string()));
        out.insert("class".into(), json!(format!("{}xx", self.status / 100)));
        out.insert("bytes".into(), json!(self.bytes.to_string()));
        if !self.agent.is_empty() {
            out.insert("agent".into(), json!(self.agent));
        }
        if let Some(d) = self.duration {
            out.insert("duration".into(), json!(format!("{d:.6}")));
        }
        out
    }
}

fn text(data: &Value, key: &str) -> String {
    data[key].as_str().unwrap_or_default().to_string()
}

fn status(code: u64) -> Option<u64> {
    (100..600).contains(&code).then_some(code)
}

fn caddy_json(data: &Value) -> Option<Entry> {
    if data["logger"].as_str() == Some("http.log.error") {
        return None;
    }
    let request = data.get("request")?;
    let client = Some(text(request, "client_ip"))
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| text(request, "remote_ip"));
    Some(Entry {
        method: request["method"].as_str()?.to_string(),
        path: request["uri"].as_str()?.to_string(),
        vhost: text(request, "host"),
        client,
        status: status(data["status"].as_u64()?)?,
        bytes: data["size"].as_u64().unwrap_or(0),
        duration: data["duration"].as_f64(),
        agent: request["headers"]["User-Agent"][0]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    })
}

fn traefik_json(data: &Value) -> Option<Entry> {
    Some(Entry {
        method: data["RequestMethod"].as_str()?.to_string(),
        path: data["RequestPath"].as_str()?.to_string(),
        vhost: text(data, "RequestHost"),
        client: text(data, "ClientHost"),
        status: status(data["DownstreamStatus"].as_u64()?)?,
        bytes: data["DownstreamContentSize"].as_u64().unwrap_or(0),
        duration: data["Duration"].as_f64().map(|n| n / 1e9),
        agent: text(data, "request_User-Agent"),
    })
}

fn common(proxy: &str, line: &str) -> Option<Entry> {
    let (head, rest) = line.split_once(" [")?;
    let client = head.split(' ').next()?.to_string();
    let (_, rest) = rest.split_once("] \"")?;
    let (request, rest) = rest.split_once("\" ")?;
    let mut request = request.split(' ');
    let method = request.next()?;
    let path = request.next()?;
    if !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let mut numbers = rest.split(' ');
    let status = status(numbers.next()?.parse().ok()?)?;
    let bytes = numbers.next()?.parse().unwrap_or(0);
    let duration = (proxy == "traefik")
        .then(|| {
            let last = rest.rsplit(' ').next()?.strip_suffix("ms")?;
            last.parse::<f64>().ok().map(|ms| ms / 1000.0)
        })
        .flatten();
    Some(Entry {
        method: method.to_string(),
        path: path.to_string(),
        vhost: String::new(),
        client,
        status,
        bytes,
        duration,
        agent: rest.split('"').nth(3).unwrap_or_default().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn reads_proxy_access_lines() {
        let nginx = parse(
            "nginx",
            r#"10.0.0.1 - - [27/Dec/2026:10:00:00 +0000] "GET /a?token=x HTTP/1.1" 404 153 "-" "curl/8" "-""#,
        )
        .unwrap();
        assert_eq!(nginx["path"], "/a");
        assert_eq!(nginx["class"], "4xx");
        assert_eq!(nginx["bytes"], "153");
        assert_eq!(nginx["agent"], "curl/8");
        assert!(!nginx.contains_key("duration"));

        let traefik = parse(
            "traefik",
            r#"10.0.0.1 - - [27/Dec/2026:10:00:00 +0000] "GET / HTTP/1.1" 200 12 "-" "-" 1 "web@docker" "http://172.0.0.2:80" 12ms"#,
        )
        .unwrap();
        assert_eq!(traefik["duration"], "0.012000");

        let caddy = parse(
            "caddy",
            r#"{"level":"info","request":{"remote_ip":"10.0.0.2","client_ip":"10.0.0.3","method":"POST","host":"a.test","uri":"/x"},"status":201,"size":5,"duration":0.5}"#,
        )
        .unwrap();
        assert_eq!(caddy["client"], "10.0.0.3");
        assert_eq!(caddy["vhost"], "a.test");

        let json = parse(
            "traefik",
            r#"{"RequestMethod":"GET","RequestPath":"/","RequestHost":"a.test","ClientHost":"10.0.0.4","DownstreamStatus":502,"DownstreamContentSize":11,"Duration":2000000}"#,
        )
        .unwrap();
        assert_eq!(json["class"], "5xx");
        assert_eq!(json["duration"], "0.002000");

        assert!(parse(
            "caddy",
            r#"{"level":"error","logger":"http.log.error","request":{"remote_ip":"10.0.0.2","method":"GET","uri":"/"},"status":502}"#,
        )
        .is_none());

        assert!(parse("nginx", "2026/12/27 10:00:00 [notice] 1#1: start").is_none());
    }
}
