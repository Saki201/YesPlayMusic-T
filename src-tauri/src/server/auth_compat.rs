//! 网易云登录接口兼容域
//!
//! 抹平 `ncm-api-rs` 与 Node 版 `NeteaseCloudMusicApi` 的结构差异，并严格收敛缓冲范围：
//! 1. 仅对精确白名单的登录/登出路由生效，拒绝宽泛前缀匹配
//! 2. 仅在 2xx + JSON 响应且确实需要注入 `cookie` 或包装 `{ code, data }` 时才缓冲并重写，
//!    高频无 Cookie 轮询（如 `/login/qr/check` 800/801/802）、错误响应、非 JSON 与超大响应直接流式透传
//! 3. 登录响应缓冲上限收敛至 512 KiB，避免对无关大载荷全量缓冲

use axum::{
    body::Body,
    extract::{Query, Request},
    http::{header, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use ncm_api_rs::{CryptoType, NcmError, RequestOption};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SmsLogin {
    phone: String,
    countrycode: String,
    captcha: String,
}

impl SmsLogin {
    // ncm-api-rs 0.1.0 的 login_cellphone 会同时把验证码填入 password。
    // 两种凭据互斥，验证码必须保留前导零。
    fn into_payload(self) -> Value {
        json!({
            "type": "1", "https": "true", "remember": "true",
            "phone": self.phone, "countrycode": self.countrycode,
            "captcha": self.captcha, "secureCaptcha": ""
        })
    }
}

#[derive(Deserialize)]
pub(super) struct LoginOptions {
    #[serde(rename = "realIP")]
    real_ip: Option<String>,
}

pub(super) async fn login_sms(
    headers: HeaderMap,
    Query(options): Query<LoginOptions>,
    Json(login): Json<SmsLogin>,
) -> Response {
    let request = RequestOption {
        crypto: CryptoType::Weapi,
        cookie: headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
        proxy: super::app_handle()
            .and_then(crate::settings::current_proxy_uri)
            .and_then(|raw| crate::net_guard::sanitize_proxy_url(&raw)),
        real_ip: options.real_ip,
        ..Default::default()
    };
    let result = super::ncm_client()
        .request("/api/w/login/cellphone", login.into_payload(), request)
        .await;
    match result {
        Ok(reply) => {
            let mut response = Json(reply.body).into_response();
            for cookie in reply.cookie {
                if let Ok(value) = cookie.parse() {
                    response.headers_mut().append(header::SET_COOKIE, value);
                }
            }
            response
        }
        Err(error) => {
            let (status, code, msg) = match error {
                NcmError::InvalidParam(msg) => (StatusCode::BAD_REQUEST, 400, msg),
                NcmError::RateLimited(msg) => (StatusCode::TOO_MANY_REQUESTS, 503, msg),
                NcmError::AuthRequired(msg) => (StatusCode::UNAUTHORIZED, 301, msg),
                NcmError::Api { code, msg } => (StatusCode::BAD_REQUEST, code, msg),
                _ => (StatusCode::BAD_GATEWAY, 502, "登录服务暂时不可用".into()),
            };
            (status, Json(json!({ "code": code, "msg": msg }))).into_response()
        }
    }
}

/// 允许缓冲并重写的登录 JSON 响应体上限（512 KiB）。
pub(super) const MAX_LOGIN_COMPAT_BODY_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoginCompatAction {
    /// 非登录兼容路径，零开销直接透传。
    PassThrough,
    /// 仅当响应包含 `Set-Cookie` 时将 Cookie 以 `;;` 拼接写入 JSON 顶层 `cookie` 字段。
    InjectCookieOnly,
    /// 除按需注入 `cookie` 外，若 JSON 顶层缺少 `data` 字段则包装为 `{ "code": 200, "data": ... }`。
    WrapQrAndInjectCookie,
}

fn normalize_path(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/"
    } else {
        trimmed
    }
}

/// 精确路由分类（路径已由 `/api` nest 剥离前缀）。
pub(super) fn classify_path(path: &str) -> LoginCompatAction {
    match normalize_path(path) {
        "/login/qr/key" | "/login/qr/create" => LoginCompatAction::WrapQrAndInjectCookie,
        "/login"
        | "/login/cellphone"
        | "/login/cellphone/sms"
        | "/login/qr/check"
        | "/login/refresh"
        | "/login/status"
        | "/logout" => LoginCompatAction::InjectCookieOnly,
        _ => LoginCompatAction::PassThrough,
    }
}

fn is_json_content_type(headers: &HeaderMap) -> bool {
    let Some(raw) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let media_type = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    media_type == "application/json" || media_type.ends_with("+json")
}

fn declared_content_length(headers: &HeaderMap) -> Option<usize> {
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<usize>().ok())
}

/// 登录接口响应兼容中间件（挂在 `/api` 子路由器内）。
///
/// 兼容契约：
/// - Node 版登录系模块会把 `Set-Cookie` 以 `';;'` 连接塞进响应体 `cookie` 字段，
///   前端 `setCookies()` 依赖它持久化 `MUSIC_U`（`src/utils/auth.js`）。
/// - Node 版 `/login/qr/key`、`/login/qr/create` 会把原始响应包进 `{ code, data }` 一层，
///   前端取 `result.data.unikey`（`src/views/loginAccount.vue`）。
pub(super) async fn login_compat(req: Request, next: Next) -> Response {
    let action = classify_path(req.uri().path());
    if action == LoginCompatAction::PassThrough {
        return next.run(req).await;
    }

    let resp = next.run(req).await;

    // 仅重写成功返回的 JSON 响应；非 2xx、非 JSON 或明确超出缓冲上限的响应直接流式透传。
    if !resp.status().is_success() || !is_json_content_type(resp.headers()) {
        return resp;
    }
    if declared_content_length(resp.headers()).is_some_and(|len| len > MAX_LOGIN_COMPAT_BODY_BYTES)
    {
        return resp;
    }

    let cookies: Vec<String> = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(String::from))
        .collect();

    // 无 Set-Cookie 且无需 QR 包装（如扫码轮询 800/801/802、无 Cookie 登出等）直接透传，零缓冲。
    if action == LoginCompatAction::InjectCookieOnly && cookies.is_empty() {
        return resp;
    }

    let (mut parts, body) = resp.into_parts();
    let bytes = match axum::body::to_bytes(body, MAX_LOGIN_COMPAT_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => return (StatusCode::BAD_GATEWAY, "login_compat 读取响应失败").into_response(),
    };

    let mut json: Value = match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) if value.is_object() => value,
        // 非 JSON 或非对象响应原样透传
        _ => return Response::from_parts(parts, Body::from(bytes)),
    };

    let mut changed = false;
    if !cookies.is_empty() && json.get("cookie").is_none() {
        json["cookie"] = Value::String(cookies.join(";;"));
        changed = true;
    }

    if action == LoginCompatAction::WrapQrAndInjectCookie && json.get("data").is_none() {
        json = serde_json::json!({ "code": 200, "data": json });
        changed = true;
    }

    if !changed {
        return Response::from_parts(parts, Body::from(bytes));
    }

    let new_bytes = serde_json::to_vec(&json).unwrap_or_else(|_| bytes.to_vec());
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(new_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sms_login_keeps_leading_zeroes_and_never_sends_a_password() {
        let mut input = json!({"phone":"12345678", "countrycode":"852", "captcha":"001234"});
        let login: SmsLogin = serde_json::from_value(input.clone()).unwrap();
        assert_eq!(
            login.into_payload(),
            json!({
                "phone":"12345678", "countrycode":"852", "captcha":"001234",
                "type":"1", "https":"true", "remember":"true", "secureCaptcha":""
            })
        );
        input["password"] = json!("001234");
        assert!(serde_json::from_value::<SmsLogin>(input).is_err());
    }
}
