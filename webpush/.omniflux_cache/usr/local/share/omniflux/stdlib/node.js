require('../../../../../runtime.js');

 //! OF_LINE: node.of:1
 //! OF_LINE: node.of:2
 //! OF_LINE: node.of:3
async function node_use(module_name) { try { //! OF_LINE: node.of:4
     //! OF_LINE: node.of:5
        const mod = require(module_name); //! OF_LINE: node.of:6
        return mod && mod.__esModule && mod.default ? mod.default : mod; //! OF_LINE: node.of:7
     //! OF_LINE: node.of:8
} catch (err) { throw err; }
} //! OF_LINE: node.of:9
 //! OF_LINE: node.of:10
 //! OF_LINE: node.of:11
async function node_new(target, args = []) { try { //! OF_LINE: node.of:12
     //! OF_LINE: node.of:13
        const argList = Array.isArray(args) ? args : [args]; //! OF_LINE: node.of:14
        return new target(...argList); //! OF_LINE: node.of:15
     //! OF_LINE: node.of:16
} catch (err) { throw err; }
} //! OF_LINE: node.of:17
 //! OF_LINE: node.of:18
 //! OF_LINE: node.of:19
async function node_call(target, method_name, args = []) { try { //! OF_LINE: node.of:20
     //! OF_LINE: node.of:21
        if (!target || typeof target[method_name] !== 'function') { //! OF_LINE: node.of:22
            throw new Error("node_call: method '" + method_name + "' not found on target"); //! OF_LINE: node.of:23
        } //! OF_LINE: node.of:24
        const argList = Array.isArray(args) ? args : [args]; //! OF_LINE: node.of:25
        return await target[method_name](...argList); //! OF_LINE: node.of:26
     //! OF_LINE: node.of:27
} catch (err) { throw err; }
} //! OF_LINE: node.of:28
 //! OF_LINE: node.of:29
 //! OF_LINE: node.of:30
async function node_on(target, event_name, task_fn) { try { //! OF_LINE: node.of:31
     //! OF_LINE: node.of:32
        if (!target || typeof target.on !== 'function') { //! OF_LINE: node.of:33
            throw new Error("node_on: target does not support .on()"); //! OF_LINE: node.of:34
        } //! OF_LINE: node.of:35
        target.on(event_name, (...args) => { //! OF_LINE: node.of:36
            const fn = typeof task_fn === 'function' ? task_fn : globalThis[task_fn]; //! OF_LINE: node.of:37
            if (typeof fn !== 'function') { //! OF_LINE: node.of:38
                throw new Error("node_on: task '" + task_fn + "' is not a function"); //! OF_LINE: node.of:39
            } //! OF_LINE: node.of:40
            return fn(...args); //! OF_LINE: node.of:41
        }); //! OF_LINE: node.of:42
        return target; //! OF_LINE: node.of:43
     //! OF_LINE: node.of:44
} catch (err) { throw err; }
} //! OF_LINE: node.of:45
 //! OF_LINE: node.of:46
 //! OF_LINE: node.of:47
async function node_get(target, prop) { try { //! OF_LINE: node.of:48
     //! OF_LINE: node.of:49
        return target != null ? target[prop] : undefined; //! OF_LINE: node.of:50
     //! OF_LINE: node.of:51
} catch (err) { throw err; }
} //! OF_LINE: node.of:52
 //! OF_LINE: node.of:53
 //! OF_LINE: node.of:54
async function node_set(target, prop, value) { try { //! OF_LINE: node.of:55
     //! OF_LINE: node.of:56
        if (target != null) { //! OF_LINE: node.of:57
            target[prop] = value; //! OF_LINE: node.of:58
        } //! OF_LINE: node.of:59
        return value; //! OF_LINE: node.of:60
     //! OF_LINE: node.of:61
} catch (err) { throw err; }
} //! OF_LINE: node.of:62
 //! OF_LINE: node.of:63
global.node_use = node_use;
global.node_new = node_new;
global.node_call = node_call;
global.node_on = node_on;
global.node_get = node_get;
global.node_set = node_set;
if (require.main === module) {
    (async () => {
        const hooks = global.__on_start_hooks || [];
        for (const hook of hooks) { await hook(); }
    })().catch(err => {
        if (typeof formatRuntimeError === 'function') { formatRuntimeError(err); } else { console.error(err); }
        process.exit(1);
    });
}