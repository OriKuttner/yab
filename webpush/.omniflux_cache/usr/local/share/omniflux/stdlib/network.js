require('../../../../../runtime.js');

 //! OF_LINE: network.of:1
 //! OF_LINE: network.of:2
 //! OF_LINE: network.of:3
    const myFetch = typeof fetch === 'function' ? fetch : (url, options = {}) => { //! OF_LINE: network.of:4
        return new Promise((resolve, reject) => { //! OF_LINE: network.of:5
            const urlObj = new URL(url); //! OF_LINE: network.of:6
            const lib = urlObj.protocol === 'https:' ? require('https') : require('http'); //! OF_LINE: network.of:7
            const reqOptions = { //! OF_LINE: network.of:8
                method: options.method || 'GET', //! OF_LINE: network.of:9
                headers: { ...(options.headers || {}) }, //! OF_LINE: network.of:10
            }; //! OF_LINE: network.of:11
            if (options.body) { //! OF_LINE: network.of:12
                reqOptions.headers['Content-Length'] = Buffer.byteLength(options.body); //! OF_LINE: network.of:13
            } //! OF_LINE: network.of:14
            const req = lib.request(url, reqOptions, (res) => { //! OF_LINE: network.of:15
                let data = ''; //! OF_LINE: network.of:16
                res.on('data', (chunk) => data += chunk); //! OF_LINE: network.of:17
                res.on('end', () => resolve({ //! OF_LINE: network.of:18
                    text: () => Promise.resolve(data) //! OF_LINE: network.of:19
                })); //! OF_LINE: network.of:20
            }); //! OF_LINE: network.of:21
            req.on('error', (err) => reject(err)); //! OF_LINE: network.of:22
            if (options.body) { //! OF_LINE: network.of:23
                req.write(options.body); //! OF_LINE: network.of:24
            } //! OF_LINE: network.of:25
            req.end(); //! OF_LINE: network.of:26
        }); //! OF_LINE: network.of:27
    }; //! OF_LINE: network.of:28
    global.myFetch = myFetch; //! OF_LINE: network.of:29
 //! OF_LINE: network.of:30
 //! OF_LINE: network.of:31
async function networkget(url, headers = {}) { try { //! OF_LINE: network.of:32
     //! OF_LINE: network.of:33
        try { //! OF_LINE: network.of:34
            const res = await myFetch(url, { //! OF_LINE: network.of:35
                method: 'GET', //! OF_LINE: network.of:36
                headers: headers || {} //! OF_LINE: network.of:37
            }); //! OF_LINE: network.of:38
            const text = await res.text(); //! OF_LINE: network.of:39
            try { //! OF_LINE: network.of:40
                return JSON.parse(text); //! OF_LINE: network.of:41
            } catch(e) { //! OF_LINE: network.of:42
                return text; //! OF_LINE: network.of:43
            } //! OF_LINE: network.of:44
        } catch(err) { //! OF_LINE: network.of:45
            throw new Error("HTTP GET request failed: " + err.message); //! OF_LINE: network.of:46
        } //! OF_LINE: network.of:47
     //! OF_LINE: network.of:48
} catch (err) { throw err; }
} //! OF_LINE: network.of:49
 //! OF_LINE: network.of:50
async function network_get(url, headers = {}) { try { //! OF_LINE: network.of:51
return await networkget(url, headers) //! OF_LINE: network.of:52
} catch (err) { throw err; }
} //! OF_LINE: network.of:53
 //! OF_LINE: network.of:54
async function networkpost(url, data, headers = {}) { try { //! OF_LINE: network.of:55
     //! OF_LINE: network.of:56
        try { //! OF_LINE: network.of:57
            const isObject = typeof data === 'object' && data !== null; //! OF_LINE: network.of:58
            const finalHeaders = { //! OF_LINE: network.of:59
                ...(isObject ? { 'Content-Type': 'application/json' } : {}), //! OF_LINE: network.of:60
                ...(headers || {}) //! OF_LINE: network.of:61
            }; //! OF_LINE: network.of:62
            const body = isObject ? JSON.stringify(data) : data; //! OF_LINE: network.of:63
             //! OF_LINE: network.of:64
            const res = await myFetch(url, { //! OF_LINE: network.of:65
                method: 'POST', //! OF_LINE: network.of:66
                headers: finalHeaders, //! OF_LINE: network.of:67
                body: body //! OF_LINE: network.of:68
            }); //! OF_LINE: network.of:69
            const text = await res.text(); //! OF_LINE: network.of:70
            try { //! OF_LINE: network.of:71
                return JSON.parse(text); //! OF_LINE: network.of:72
            } catch(e) { //! OF_LINE: network.of:73
                return text; //! OF_LINE: network.of:74
            } //! OF_LINE: network.of:75
        } catch(err) { //! OF_LINE: network.of:76
            throw new Error("HTTP POST request failed: " + err.message); //! OF_LINE: network.of:77
        } //! OF_LINE: network.of:78
     //! OF_LINE: network.of:79
} catch (err) { throw err; }
} //! OF_LINE: network.of:80
 //! OF_LINE: network.of:81
async function network_post(url, data, headers = {}) { try { //! OF_LINE: network.of:82
return await networkpost(url, data, headers) //! OF_LINE: network.of:83
} catch (err) { throw err; }
} //! OF_LINE: network.of:84
 //! OF_LINE: network.of:85
async function uploadfile(req, dest_dir) { try { //! OF_LINE: network.of:86
     //! OF_LINE: network.of:87
    return new Promise((resolve, reject) => { //! OF_LINE: network.of:88
        const contentType = req.headers['content-type'] || ''; //! OF_LINE: network.of:89
        const boundaryMatch = contentType.match(/boundary=(.+)/); //! OF_LINE: network.of:90
        if (!boundaryMatch) { //! OF_LINE: network.of:91
            reject(new Error("לא נמצא Multipart boundary בבקשה")); //! OF_LINE: network.of:92
            return; //! OF_LINE: network.of:93
        } //! OF_LINE: network.of:94
         //! OF_LINE: network.of:95
        const boundary = Buffer.from('--' + boundaryMatch[1]); //! OF_LINE: network.of:96
        const chunks = []; //! OF_LINE: network.of:97
         //! OF_LINE: network.of:98
        req.on('data', chunk => chunks.push(chunk)); //! OF_LINE: network.of:99
        req.on('end', () => { //! OF_LINE: network.of:100
            try { //! OF_LINE: network.of:101
                const fs = require('fs'); //! OF_LINE: network.of:102
                const path = require('path'); //! OF_LINE: network.of:103
                const buffer = Buffer.concat(chunks); //! OF_LINE: network.of:104
                const parts = []; //! OF_LINE: network.of:105
                let start = 0; //! OF_LINE: network.of:106
                 //! OF_LINE: network.of:107
                // Split buffer by boundary //! OF_LINE: network.of:108
                while (start < buffer.length) { //! OF_LINE: network.of:109
                    const index = buffer.indexOf(boundary, start); //! OF_LINE: network.of:110
                    if (index === -1) break; //! OF_LINE: network.of:111
                     //! OF_LINE: network.of:112
                    const nextIndex = buffer.indexOf(boundary, index + boundary.length); //! OF_LINE: network.of:113
                    if (nextIndex === -1) break; //! OF_LINE: network.of:114
                     //! OF_LINE: network.of:115
                    const part = buffer.slice(index + boundary.length + 2, nextIndex - 2); // Remove \r\n //! OF_LINE: network.of:116
                    parts.push(part); //! OF_LINE: network.of:117
                    start = nextIndex; //! OF_LINE: network.of:118
                } //! OF_LINE: network.of:119
                 //! OF_LINE: network.of:120
                req.body = req.body || {}; //! OF_LINE: network.of:121
                req.files = req.files || []; //! OF_LINE: network.of:122
                 //! OF_LINE: network.of:123
                for (const part of parts) { //! OF_LINE: network.of:124
                    const headerEnd = part.indexOf(Buffer.from('\r\n\r\n')); //! OF_LINE: network.of:125
                    if (headerEnd === -1) continue; //! OF_LINE: network.of:126
                     //! OF_LINE: network.of:127
                    const headersStr = part.slice(0, headerEnd).toString(); //! OF_LINE: network.of:128
                    const body = part.slice(headerEnd + 4); //! OF_LINE: network.of:129
                     //! OF_LINE: network.of:130
                    const nameMatch = headersStr.match(/name=\x22([^\x22]+)\x22/); //! OF_LINE: network.of:131
                    const filenameMatch = headersStr.match(/filename=\x22([^\x22]+)\x22/); //! OF_LINE: network.of:132
                     //! OF_LINE: network.of:133
                    if (nameMatch) { //! OF_LINE: network.of:134
                        const fieldName = nameMatch[1]; //! OF_LINE: network.of:135
                        if (filenameMatch) { //! OF_LINE: network.of:136
                            // File field //! OF_LINE: network.of:137
                            const originalName = filenameMatch[1]; //! OF_LINE: network.of:138
                            if (!originalName) continue; //! OF_LINE: network.of:139
                             //! OF_LINE: network.of:140
                            const ext = path.extname(originalName); //! OF_LINE: network.of:141
                            const uniqueFilename = Date.now() + "-" + Math.round(Math.random() * 1e9) + ext; //! OF_LINE: network.of:142
                            const fullPath = path.join(dest_dir, uniqueFilename); //! OF_LINE: network.of:143
                             //! OF_LINE: network.of:144
                            // Save file to disk //! OF_LINE: network.of:145
                            fs.writeFileSync(fullPath, body); //! OF_LINE: network.of:146
                             //! OF_LINE: network.of:147
                            const fileMetadata = { //! OF_LINE: network.of:148
                                fieldname: fieldName, //! OF_LINE: network.of:149
                                originalname: originalName, //! OF_LINE: network.of:150
                                filename: uniqueFilename, //! OF_LINE: network.of:151
                                path: fullPath, //! OF_LINE: network.of:152
                                size: body.length //! OF_LINE: network.of:153
                            }; //! OF_LINE: network.of:154
                             //! OF_LINE: network.of:155
                            req.files.push(fileMetadata); //! OF_LINE: network.of:156
                            if (!req.file) { //! OF_LINE: network.of:157
                                req.file = fileMetadata; // Shortcut to the first file //! OF_LINE: network.of:158
                            } //! OF_LINE: network.of:159
                        } else { //! OF_LINE: network.of:160
                            // Regular text field //! OF_LINE: network.of:161
                            req.body[fieldName] = body.toString('utf8').trim(); //! OF_LINE: network.of:162
                        } //! OF_LINE: network.of:163
                    } //! OF_LINE: network.of:164
                } //! OF_LINE: network.of:165
                resolve(true); //! OF_LINE: network.of:166
            } catch (err) { //! OF_LINE: network.of:167
                reject(err); //! OF_LINE: network.of:168
            } //! OF_LINE: network.of:169
        }); //! OF_LINE: network.of:170
         //! OF_LINE: network.of:171
        req.on('error', err => reject(err)); //! OF_LINE: network.of:172
    }); //! OF_LINE: network.of:173
     //! OF_LINE: network.of:174
} catch (err) { throw err; }
} //! OF_LINE: network.of:175
 //! OF_LINE: network.of:176
async function upload_file(req, dest_dir) { try { //! OF_LINE: network.of:177
return await uploadfile(req, dest_dir) //! OF_LINE: network.of:178
} catch (err) { throw err; }
} //! OF_LINE: network.of:179
 //! OF_LINE: network.of:180
async function http_send_json(res, status = 200, data = null) { try { //! OF_LINE: network.of:181
     //! OF_LINE: network.of:182
        try { //! OF_LINE: network.of:183
            const body = typeof data === 'string' ? data : JSON.stringify(data !== undefined ? data : null); //! OF_LINE: network.of:184
            if (typeof res.setHeader === 'function') { //! OF_LINE: network.of:185
                res.setHeader('Content-Type', 'application/json; charset=utf-8'); //! OF_LINE: network.of:186
            } //! OF_LINE: network.of:187
            res.statusCode = status; //! OF_LINE: network.of:188
            res.end(body); //! OF_LINE: network.of:189
        } catch (err) { //! OF_LINE: network.of:190
            throw new Error("http_send_json failed: " + err.message); //! OF_LINE: network.of:191
        } //! OF_LINE: network.of:192
     //! OF_LINE: network.of:193
} catch (err) { throw err; }
} //! OF_LINE: network.of:194
 //! OF_LINE: network.of:195
async function http_send_html(res, status = 200, html = "") { try { //! OF_LINE: network.of:196
     //! OF_LINE: network.of:197
        try { //! OF_LINE: network.of:198
            const content = String(html !== undefined && html !== null ? html : ''); //! OF_LINE: network.of:199
            if (typeof res.setHeader === 'function') { //! OF_LINE: network.of:200
                res.setHeader('Content-Type', 'text/html; charset=utf-8'); //! OF_LINE: network.of:201
            } //! OF_LINE: network.of:202
            res.statusCode = status; //! OF_LINE: network.of:203
            res.end(content); //! OF_LINE: network.of:204
        } catch (err) { //! OF_LINE: network.of:205
            throw new Error("http_send_html failed: " + err.message); //! OF_LINE: network.of:206
        } //! OF_LINE: network.of:207
     //! OF_LINE: network.of:208
} catch (err) { throw err; }
} //! OF_LINE: network.of:209
 //! OF_LINE: network.of:210
async function http_redirect(res, target_url) { try { //! OF_LINE: network.of:211
     //! OF_LINE: network.of:212
        try { //! OF_LINE: network.of:213
            if (typeof res.redirect === 'function') { //! OF_LINE: network.of:214
                return res.redirect(target_url); //! OF_LINE: network.of:215
            } //! OF_LINE: network.of:216
            if (typeof res.setHeader === 'function') { //! OF_LINE: network.of:217
                res.setHeader('Location', target_url); //! OF_LINE: network.of:218
            } //! OF_LINE: network.of:219
            res.statusCode = 302; //! OF_LINE: network.of:220
            res.end(); //! OF_LINE: network.of:221
        } catch (err) { //! OF_LINE: network.of:222
            throw new Error("http_redirect failed: " + err.message); //! OF_LINE: network.of:223
        } //! OF_LINE: network.of:224
     //! OF_LINE: network.of:225
} catch (err) { throw err; }
} //! OF_LINE: network.of:226
 //! OF_LINE: network.of:227
async function http_read_body_json(req) { try { //! OF_LINE: network.of:228
     //! OF_LINE: network.of:229
        return new Promise((resolve, reject) => { //! OF_LINE: network.of:230
            if (req.body && typeof req.body === 'object' && Object.keys(req.body).length > 0) { //! OF_LINE: network.of:231
                return resolve(req.body); //! OF_LINE: network.of:232
            } //! OF_LINE: network.of:233
            let rawData = ''; //! OF_LINE: network.of:234
            req.on('data', chunk => { //! OF_LINE: network.of:235
                rawData += chunk; //! OF_LINE: network.of:236
            }); //! OF_LINE: network.of:237
            req.on('end', () => { //! OF_LINE: network.of:238
                if (!rawData || rawData.trim() === '') { //! OF_LINE: network.of:239
                    return resolve({}); //! OF_LINE: network.of:240
                } //! OF_LINE: network.of:241
                try { //! OF_LINE: network.of:242
                    const parsed = JSON.parse(rawData); //! OF_LINE: network.of:243
                    req.body = parsed; //! OF_LINE: network.of:244
                    resolve(parsed); //! OF_LINE: network.of:245
                } catch (e) { //! OF_LINE: network.of:246
                    reject(new Error("Failed to parse request body JSON: " + e.message)); //! OF_LINE: network.of:247
                } //! OF_LINE: network.of:248
            }); //! OF_LINE: network.of:249
            req.on('error', err => reject(err)); //! OF_LINE: network.of:250
        }); //! OF_LINE: network.of:251
     //! OF_LINE: network.of:252
} catch (err) { throw err; }
} //! OF_LINE: network.of:253
 //! OF_LINE: network.of:254
async function query_param(req, name) { try { //! OF_LINE: network.of:255
     //! OF_LINE: network.of:256
        if (req.query && req.query[name] !== undefined) { //! OF_LINE: network.of:257
            return req.query[name]; //! OF_LINE: network.of:258
        } //! OF_LINE: network.of:259
        if (req.url) { //! OF_LINE: network.of:260
            try { //! OF_LINE: network.of:261
                const dummyBase = 'http://localhost'; //! OF_LINE: network.of:262
                const parsedUrl = new URL(req.url, dummyBase); //! OF_LINE: network.of:263
                const val = parsedUrl.searchParams.get(name); //! OF_LINE: network.of:264
                if (val !== null) return val; //! OF_LINE: network.of:265
            } catch (e) {} //! OF_LINE: network.of:266
        } //! OF_LINE: network.of:267
        return null; //! OF_LINE: network.of:268
     //! OF_LINE: network.of:269
} catch (err) { throw err; }
} //! OF_LINE: network.of:270
 //! OF_LINE: network.of:271
async function sse_handle_connect(req, res) { try { //! OF_LINE: network.of:272
     //! OF_LINE: network.of:273
        if (typeof res.setHeader === 'function') { //! OF_LINE: network.of:274
            res.setHeader('Content-Type', 'text/event-stream'); //! OF_LINE: network.of:275
            res.setHeader('Cache-Control', 'no-cache'); //! OF_LINE: network.of:276
            res.setHeader('Connection', 'keep-alive'); //! OF_LINE: network.of:277
            if (typeof res.flushHeaders === 'function') { //! OF_LINE: network.of:278
                res.flushHeaders(); //! OF_LINE: network.of:279
            } //! OF_LINE: network.of:280
        } //! OF_LINE: network.of:281
        res.statusCode = 200; //! OF_LINE: network.of:282
 //! OF_LINE: network.of:283
        if (!global.phoneClients) { //! OF_LINE: network.of:284
            global.phoneClients = []; //! OF_LINE: network.of:285
        } //! OF_LINE: network.of:286
        if (!global.phoneClients.includes(res)) { //! OF_LINE: network.of:287
            global.phoneClients.push(res); //! OF_LINE: network.of:288
        } //! OF_LINE: network.of:289
 //! OF_LINE: network.of:290
        const cleanup = () => { //! OF_LINE: network.of:291
            if (global.phoneClients) { //! OF_LINE: network.of:292
                const idx = global.phoneClients.indexOf(res); //! OF_LINE: network.of:293
                if (idx !== -1) { //! OF_LINE: network.of:294
                    global.phoneClients.splice(idx, 1); //! OF_LINE: network.of:295
                } //! OF_LINE: network.of:296
            } //! OF_LINE: network.of:297
        }; //! OF_LINE: network.of:298
 //! OF_LINE: network.of:299
        if (typeof req.on === 'function') { //! OF_LINE: network.of:300
            req.on('close', cleanup); //! OF_LINE: network.of:301
        } //! OF_LINE: network.of:302
        if (typeof res.on === 'function') { //! OF_LINE: network.of:303
            res.on('close', cleanup); //! OF_LINE: network.of:304
        } //! OF_LINE: network.of:305
        return res; //! OF_LINE: network.of:306
     //! OF_LINE: network.of:307
} catch (err) { throw err; }
} //! OF_LINE: network.of:308
 //! OF_LINE: network.of:309
 //! OF_LINE: network.of:310
 //! OF_LINE: network.of:311
global.networkget = networkget;
global.network_get = network_get;
global.networkpost = networkpost;
global.network_post = network_post;
global.uploadfile = uploadfile;
global.upload_file = upload_file;
global.http_send_json = http_send_json;
global.http_send_html = http_send_html;
global.http_redirect = http_redirect;
global.http_read_body_json = http_read_body_json;
global.query_param = query_param;
global.sse_handle_connect = sse_handle_connect;
if (typeof myFetch !== 'undefined') global.myFetch = myFetch;
if (typeof urlObj !== 'undefined') global.urlObj = urlObj;
if (typeof lib !== 'undefined') global.lib = lib;
if (typeof reqOptions !== 'undefined') global.reqOptions = reqOptions;
if (typeof req !== 'undefined') global.req = req;
if (typeof data !== 'undefined') global.data = data;
if (require.main === module) {
    (async () => {
        const hooks = global.__on_start_hooks || [];
        for (const hook of hooks) { await hook(); }
    })().catch(err => {
        if (typeof formatRuntimeError === 'function') { formatRuntimeError(err); } else { console.error(err); }
        process.exit(1);
    });
}