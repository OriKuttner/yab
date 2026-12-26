require('./runtime.js');

 //! OF_LINE: server.of:1
 //! OF_LINE: server.of:2
require('./usr/local/share/omniflux/stdlib/node.js'); //! OF_LINE: server.of:3
require('./usr/local/share/omniflux/stdlib/network.js'); //! OF_LINE: server.of:4
 //! OF_LINE: server.of:5
 //! OF_LINE: server.of:6
redis_url = "redis://127.0.0.1:6379" //! OF_LINE: server.of:7
pubsub_channel = "webpush:events" //! OF_LINE: server.of:8
 //! OF_LINE: server.of:9
redis_client = null //! OF_LINE: server.of:10
redis_sub = null //! OF_LINE: server.of:11
crypto_mod = null //! OF_LINE: server.of:12
sse_clients = {} //! OF_LINE: server.of:13
 //! OF_LINE: server.of:14
async function on_redis_error(err) { try { //! OF_LINE: server.of:15
print("Redis error:", err) //! OF_LINE: server.of:16
} catch (err) { throw err; }
} //! OF_LINE: server.of:17
 //! OF_LINE: server.of:18
async function on_redis_message(channel, message) { try { //! OF_LINE: server.of:19
json_mod = await node_get(globalThis, "JSON") //! OF_LINE: server.of:20
data = await node_call(json_mod, "parse", [message]) //! OF_LINE: server.of:21
devid = data.devid //! OF_LINE: server.of:22
 //! OF_LINE: server.of:23
client_res = await node_get(sse_clients, devid) //! OF_LINE: server.of:24
if (client_res != null) { //! OF_LINE: server.of:25
event_type = data.type || "webpush" //! OF_LINE: server.of:26
event_payload = "event: " + event_type + "\ndata: " + message + "\n\n" //! OF_LINE: server.of:27
await node_call(client_res, "write", [event_payload]) //! OF_LINE: server.of:28
} //! OF_LINE: server.of:29
} catch (err) { throw err; }
} //! OF_LINE: server.of:30
 //! OF_LINE: server.of:31
if (!global.app) { //! OF_LINE: server.of:32
    const express = require('express'); //! OF_LINE: server.of:32
    global.express = express; //! OF_LINE: server.of:32
    global.app = express(); //! OF_LINE: server.of:32
    global.app.use(express.json({ limit: '50mb' })); //! OF_LINE: server.of:32
    global.app.use(express.urlencoded({ extended: true, limit: '50mb' })); //! OF_LINE: server.of:32
    global.app.use(async (req, res, next) => { //! OF_LINE: server.of:32
        try { //! OF_LINE: server.of:32
            const hooks = global.__on_request_hooks || []; //! OF_LINE: server.of:32
            for (const hook of hooks) { //! OF_LINE: server.of:32
                if (!res.headersSent) { await hook(req, res); } //! OF_LINE: server.of:32
            } //! OF_LINE: server.of:32
            if (!res.headersSent) { next(); } //! OF_LINE: server.of:32
        } catch (e) { next(e); } //! OF_LINE: server.of:32
    }); //! OF_LINE: server.of:32
} //! OF_LINE: server.of:32
var express = global.express; //! OF_LINE: server.of:32
var app = global.app; //! OF_LINE: server.of:32
app.post("/register", async (req, res) => { try { //! OF_LINE: server.of:32
body = await http_read_body_json(req) //! OF_LINE: server.of:33
devid = body.devid //! OF_LINE: server.of:34
if (!devid) { //! OF_LINE: server.of:35
await http_send_json(res, 400, { error: "Missing devid" }) //! OF_LINE: server.of:36
return //! OF_LINE: server.of:37
} //! OF_LINE: server.of:38
 //! OF_LINE: server.of:39
id = await node_call(crypto_mod, "randomUUID", []) //! OF_LINE: server.of:40
json_mod = await node_get(globalThis, "JSON") //! OF_LINE: server.of:41
record = await node_call(json_mod, "stringify", [{ id: id, devid: devid }]) //! OF_LINE: server.of:42
await node_call(redis_client, "set", ["sub:" + id, record]) //! OF_LINE: server.of:43
 //! OF_LINE: server.of:44
proc = await node_get(globalThis, "process") //! OF_LINE: server.of:45
base_url = proc.env.PUBLIC_URL || "https://vector.heliconbooks.com/relay" //! OF_LINE: server.of:46
 //! OF_LINE: server.of:47
await http_send_json(res, 201, { //! OF_LINE: server.of:48
id: id, //! OF_LINE: server.of:49
endpoint: base_url + "/push/" + id //! OF_LINE: server.of:50
}) //! OF_LINE: server.of:51
} catch (err) {
    if (typeof next === 'function') { next(err); } else { console.error(err); if (!res.headersSent) { res.status(500).json({ error: err.message }); } }
} }); //! OF_LINE: server.of:52
 //! OF_LINE: server.of:53
app.post("/push/:id", async (req, res) => { try { //! OF_LINE: server.of:54
sub_id = req.params.id //! OF_LINE: server.of:55
raw_sub = await node_call(redis_client, "get", ["sub:" + sub_id]) //! OF_LINE: server.of:56
if (!raw_sub) { //! OF_LINE: server.of:57
await http_send_json(res, 404, { error: "Subscription not found" }) //! OF_LINE: server.of:58
return //! OF_LINE: server.of:59
} //! OF_LINE: server.of:60
 //! OF_LINE: server.of:61
json_mod = await node_get(globalThis, "JSON") //! OF_LINE: server.of:62
sub_data = await node_call(json_mod, "parse", [raw_sub]) //! OF_LINE: server.of:63
devid = sub_data.devid //! OF_LINE: server.of:64
 //! OF_LINE: server.of:65
consumers = await node_use("stream/consumers") //! OF_LINE: server.of:66
raw_buf = await node_call(consumers, "buffer", [req]) //! OF_LINE: server.of:67
base64_payload = await node_call(raw_buf, "toString", ["base64"]) //! OF_LINE: server.of:68
 //! OF_LINE: server.of:69
if (base64_payload == "" && req.body) { //! OF_LINE: server.of:70
body_str = await node_call(json_mod, "stringify", [req.body]) //! OF_LINE: server.of:71
buf_mod = await node_get(globalThis, "Buffer") //! OF_LINE: server.of:72
body_buf = await node_call(buf_mod, "from", [body_str]) //! OF_LINE: server.of:73
base64_payload = await node_call(body_buf, "toString", ["base64"]) //! OF_LINE: server.of:74
} //! OF_LINE: server.of:75
 //! OF_LINE: server.of:76
event_data = await node_call(json_mod, "stringify", [{ //! OF_LINE: server.of:77
devid: devid, //! OF_LINE: server.of:78
subId: sub_id, //! OF_LINE: server.of:79
payload: base64_payload //! OF_LINE: server.of:80
}]) //! OF_LINE: server.of:81
 //! OF_LINE: server.of:82
await node_call(redis_client, "publish", [pubsub_channel, event_data]) //! OF_LINE: server.of:83
await http_send_json(res, 202, { status: "published", subId: sub_id }) //! OF_LINE: server.of:84
} catch (err) {
    if (typeof next === 'function') { next(err); } else { console.error(err); if (!res.headersSent) { res.status(500).json({ error: err.message }); } }
} }); //! OF_LINE: server.of:85
 //! OF_LINE: server.of:86
app.post("/cmd/:devid", async (req, res) => { try { //! OF_LINE: server.of:87
proc = await node_get(globalThis, "process") //! OF_LINE: server.of:88
expected_key = proc.env.VECTOR_API_KEY || "office_manager_secure_key_2026" //! OF_LINE: server.of:89
req_key = req.headers["x-api-key"] //! OF_LINE: server.of:90
if (req_key != expected_key) { //! OF_LINE: server.of:91
await http_send_json(res, 401, { error: "Unauthorized" }) //! OF_LINE: server.of:92
return //! OF_LINE: server.of:93
} //! OF_LINE: server.of:94
 //! OF_LINE: server.of:95
devid = req.params.devid //! OF_LINE: server.of:96
cmd_body = await http_read_body_json(req) //! OF_LINE: server.of:97
json_mod = await node_get(globalThis, "JSON") //! OF_LINE: server.of:98
event_data = await node_call(json_mod, "stringify", [{ //! OF_LINE: server.of:99
type: "vector_cmd", //! OF_LINE: server.of:100
devid: devid, //! OF_LINE: server.of:101
cmd: cmd_body //! OF_LINE: server.of:102
}]) //! OF_LINE: server.of:103
 //! OF_LINE: server.of:104
await node_call(redis_client, "publish", [pubsub_channel, event_data]) //! OF_LINE: server.of:105
await http_send_json(res, 202, { status: "dispatched", devid: devid }) //! OF_LINE: server.of:106
} catch (err) {
    if (typeof next === 'function') { next(err); } else { console.error(err); if (!res.headersSent) { res.status(500).json({ error: err.message }); } }
} }); //! OF_LINE: server.of:107
 //! OF_LINE: server.of:108
app.get("/events/:devid", async (req, res) => { try { //! OF_LINE: server.of:109
devid = req.params.devid //! OF_LINE: server.of:110
if (!devid) { //! OF_LINE: server.of:111
await http_send_json(res, 400, { error: "Missing devid" }) //! OF_LINE: server.of:112
return //! OF_LINE: server.of:113
} //! OF_LINE: server.of:114
 //! OF_LINE: server.of:115
await node_call(res, "writeHead", [200, { //! OF_LINE: server.of:116
"Content-Type": "text/event-stream", //! OF_LINE: server.of:117
"Cache-Control": "no-cache", //! OF_LINE: server.of:118
"Connection": "keep-alive" //! OF_LINE: server.of:119
}]) //! OF_LINE: server.of:120
 //! OF_LINE: server.of:121
await node_call(res, "write", [": connected\n\n"]) //! OF_LINE: server.of:122
await node_set(sse_clients, devid, res) //! OF_LINE: server.of:123
} catch (err) {
    if (typeof next === 'function') { next(err); } else { console.error(err); if (!res.headersSent) { res.status(500).json({ error: err.message }); } }
} }); //! OF_LINE: server.of:124
 //! OF_LINE: server.of:125
async function __on_start_1() { //! OF_LINE: server.of:126
crypto_mod = await node_use("crypto") //! OF_LINE: server.of:127
Redis = await node_use("ioredis") //! OF_LINE: server.of:128
 //! OF_LINE: server.of:129
redis_client = await node_new(Redis, [redis_url]) //! OF_LINE: server.of:130
redis_sub = await node_new(Redis, [redis_url]) //! OF_LINE: server.of:131
 //! OF_LINE: server.of:132
await node_on(redis_client, "error", "on_redis_error") //! OF_LINE: server.of:133
await node_on(redis_sub, "error", "on_redis_error") //! OF_LINE: server.of:134
await node_on(redis_sub, "message", "on_redis_message") //! OF_LINE: server.of:135
 //! OF_LINE: server.of:136
await node_call(redis_sub, "subscribe", [pubsub_channel]) //! OF_LINE: server.of:137
print("OmniFlux Web Push + SSE server starting on port 3456") //! OF_LINE: server.of:138
} //! OF_LINE: server.of:139
 //! OF_LINE: server.of:140
 //! OF_LINE: server.of:142
global.on_redis_error = on_redis_error;
global.on_redis_message = on_redis_message;
global.__on_start_hooks = global.__on_start_hooks || [];
global.__on_start_hooks.push(__on_start_1);
global.__app_root = process.cwd();
(global.app || app).listen(3456, (err) => { if (err) throw err; console.log('Server started on port ' + 3456); });
(async () => {
    const hooks = global.__on_start_hooks || [];
    for (const hook of hooks) { await hook(); }
})().catch(err => {
    if (typeof formatRuntimeError === 'function') { formatRuntimeError(err); } else { console.error(err); }
    process.exit(1);
});