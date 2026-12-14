"""Narrow LLVM IR to 8086 lowering for this non-recursive small-model port.

The C compiler supplies 16-bit words/pointers. Each SSA spill and local has
a DGROUP slot. Native calls use near return and caller cleanup. Imported
calls push Pascal arguments, expanding near pointers into DS:offset.
"""
import re
from struct import pack, pack_into

# Module, ordinal, argument widths: w word, p data pointer, l unsigned
# low word of DWORD (also numeric resource pointers with a null selector).
API = {
    'GetProfileString':(1,58,'ppppw'), 'GetProfileInt':(1,57,'ppw'),
    'lstrcpy':(1,88,'pp'), 'lstrcat':(1,89,'pp'),
    '_lcreat':(1,83,'pw'), '_lopen':(1,85,'pw'), '_lclose':(1,81,'w'),
    '_lread':(1,82,'wpw'), '_lwrite':(1,86,'wpw'),
    'RegisterWindowMessage':(2,118,'p'), 'RegisterClass':(2,57,'p'),
    'LoadIcon':(2,174,'wl'), 'LoadCursor':(2,173,'wl'),
    'LoadAccelerators':(2,177,'wl'), 'LoadString':(2,176,'wwpw'),
    'CreateFrame':(2,41,'ppwwwwwwwwwl'), 'GetClientRect':(2,33,'wp'),
    'SendMessage':(2,111,'wwwl'), 'SetWindowText':(2,37,'wp'),
    'GetWindowText':(2,36,'wpw'), 'GetWindowTextLength':(2,38,'w'),
    'ShowWindow':(2,42,'ww'), 'UpdateWindow':(2,124,'w'),
    'SetFocus':(2,22,'w'), 'DestroyWindow':(2,53,'w'),
    'GetMessage':(2,108,'pwww'), 'TranslateAccelerator':(2,178,'wwp'),
    'IsDialogMessage':(2,90,'wp'), 'TranslateMessage':(2,113,'p'),
    'DispatchMessage':(2,114,'p'), 'DefWindowProc':(2,107,'wwwl'),
    'PostQuitMessage':(2,6,'w'), 'MessageBox':(2,1,'wppw'),
    'CreateFontIndirect':(3,57,'p'),
    'GetOpenFileName':(4,1,'p'), 'GetSaveFileName':(4,2,'p'),
}


def word(n):
    return pack('<H', n & 65535)


def lower(ir):
    data = bytearray(16)
    code = bytearray()
    labels, slots, sizes, fields = {}, {}, {}, {}
    branches, patches, proc_sites = [], [], []

    def alloc(n):
        if len(data) % 2:
            data.append(0)
        start = len(data)
        data.extend(bytes(n))
        return start

    def size(t):
        if t in sizes:
            return sizes[t]
        if t in ('i16','ptr'):
            return 2
        a = re.fullmatch(r'\[(\d+) x i(8|16)\]', t)
        if not a:
            raise ValueError(t)
        return int(a[1])*int(a[2])//8

    def emit(s):
        code.extend(bytes.fromhex(s))

    def jump(name, op='e9'):
        emit(op)
        branches.append((len(code), name))
        code.extend(b'\0\0')

    def key(x):
        return fn+x if x.startswith('%') else x

    def load(x):
        if x == '@NOTEPAD_WndProc':
            emit('b8')
            proc_sites.append(len(code))
            code.extend(word(0))
        elif x.startswith(('%','@')):
            literal, value = slots[key(x)]
            emit('b8' if literal else 'a1')
            code.extend(word(value))
        else:
            emit('b8')
            code.extend(word(int(x)))

    def offset(t, i):
        if t in fields:
            return fields[t][int(i)]
        return int(i)*(2 if t.endswith('i16]') else 1)

    def constant(m):
        t, base, index = m.groups()
        return str(slots[base][1]+offset(t,index))

    def call(name, args):
        if name == 'DataSelector':
            emit('8c d8')
        elif name in API:
            module, ordinal, fmt = API[name]
            if name == 'RegisterClass':
                load(args[0])
                # Write CS and DS into the far WNDPROC and class name fields.
                emit('89 c3 8c 4f 04 8c 5f 18')
            for arg, how in zip(args, fmt, strict=True):
                if how == 'p' and arg != '0':
                    emit('1e')
                elif how in 'pl':
                    emit('6a 00')
                load(arg)
                emit('50')
            emit('9a')
            patches.append(pack('<BBHHH',3,1,len(code),module,ordinal))
            emit('ff ff 00 00')
        else:
            for arg in args[::-1]:
                load(arg)
                emit('50')
            jump('@'+name,'e8')
            if args:
                emit('83 c4')
                code.append(2*len(args))

    for line in ir.splitlines():
        if line.startswith('%struct.'):
            tag, types = line.split(' = type ')
            fields[tag] = []
            n = 0
            for t in types[2:-2].split(', '):
                fields[tag].append(n)
                n += size(t)
            sizes[tag] = n
        if line.startswith('@'):
            name = line.split()[0]
            typ, init = re.search(r'(?:constant|global) (.*?) (zeroinitializer|c".*"|0),',line).groups()
            start = alloc(size(typ))
            slots[name] = (True,start)
            if init.startswith('c"'):
                raw = re.sub(r'\\([0-9a-fA-F]{2})',lambda m:chr(int(m[1],16)),init[2:-1]).encode('latin1')
                assert len(raw)==size(typ)
                data[start:start+len(raw)] = raw

    # Startup: instance selector, no previous instance, empty command line, normal show.
    call('WinMain',['23','0','0','1'])
    emit('cb')
    fn = None
    for raw in ir.splitlines():
        line = raw.split(';')[0].strip()
        if line.startswith('define '):
            fn, params = re.search(r'(@\w+)\((.*?)\)',line).groups()
            labels[fn] = len(code)
            emit('55 89 e5')
            for i, arg in enumerate(re.findall(r'%\d+',params)):
                addr = alloc(2)
                slots[key(arg)] = (False,addr)
                emit('8b 46')
                code.append([14,12,10,6][i] if fn=='@NOTEPAD_WndProc' else 4+2*i)
                emit('a3')
                code.extend(word(addr))
            continue
        if line == '}':
            fn = None
        if not fn or not line:
            continue
        if line.endswith(':'):
            labels[key('%'+line[:-1])] = len(code)
            continue
        line = re.sub(r'getelementptr(?: inbounds)?(?: nuw)? \(([^,]+), ptr (@[.\w]+), i\d+ 0, i\d+ (\d+)\)',constant,line)
        line = re.sub(r'ptrtoint \(ptr (@[.\w]+) to i16\)',r'\1',line)
        dest = None
        if ' = ' in line:
            dest, line = line.split(' = ')
        op = line.split()[0]
        if op == 'alloca':
            slots[key(dest)] = (True,alloc(size(line[7:].split(',')[0])))
            continue
        if op == 'getelementptr':
            t, base, _, idx = line.split(', ')
            t = re.sub('^getelementptr (inbounds )?(nuw )?','',t)
            load(base.split()[-1])
            idx = idx.split()[-1]
            if idx.startswith('%'):
                assert t.endswith('i8]')
                emit('89 c3')
                load(idx)
                emit('01 d8')
            else:
                emit('05')
                code.extend(word(offset(t,idx)))
        elif op == 'store':
            val, dst = line.split(', ')[:2]
            load(dst.split()[-1])
            emit('89 c3')
            load(val.split()[-1])
            emit('88 07' if val.startswith('store i8 ') else '89 07')
        elif op == 'load':
            load(line.split(', ')[1].split()[-1])
            emit('89 c3')
            emit('31 c0 8a 07' if line.startswith('load i8,') else '8b 07')
        elif op=='call':
            name,args = re.search(r'@(\w+)\((.*)\)',line).groups()
            call(name,[a.split()[-1] for a in args.split(', ') if a])
        elif op=='ret':
            if line!='ret void':
                load(line.split()[-1])
            emit('c9')
            emit('ca 0a 00' if fn=='@NOTEPAD_WndProc' else 'c3')
        elif op=='br':
            parts=line.split(', ')
            if len(parts)==3:
                load(parts[0].split()[-1])
                emit('85 c0 74 03')
                jump(key(parts[1].split()[-1]))
            jump(key(parts[-1].split()[-1]))
        elif op=='switch':
            load(line.split(',')[0].split()[-1])
            default=key(line.split()[-2])
        elif op=='i16':
            emit('3d')
            code.extend(word(int(line.split()[1][:-1])))
            emit('75 03')
            jump(key(line.split()[-1]))
        elif op==']':
            jump(default)
        elif op in ['icmp','or','and']:
            a,b=line.split(', ')
            load(b)
            emit('89 c3')
            load(a.split()[-1])
            if op=='icmp':
                emit('39 d8 b8 01 00')
                emit({'eq':'74','ne':'75','ugt':'77'}[a.split()[1]])
                emit('03 b8 00 00')
            else:
                emit('09 d8' if op=='or' else '21 d8')
        elif op=='select':
            test,a,b=line.split(', ')
            load(test.split()[-1])
            emit('85 c0 74 05')
            load(a.split()[-1])
            emit('eb 03')
            load(b.split()[-1])
        elif op=='zext':
            load(line.split()[2])
        else:
            raise ValueError(line)
        if dest:
            addr=alloc(2)
            slots[key(dest)]=(False,addr)
            emit('a3')
            code.extend(word(addr))
    for at,label in branches:
        code[at:at+2]=word(labels[label]-at-2)
    for at in proc_sites:
        code[at:at+2] = word(labels["@NOTEPAD_WndProc"])
    return code,data,patches
