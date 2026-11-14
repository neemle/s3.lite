import os
import random

os.makedirs('/work', exist_ok=True)
r = random.Random(7)


def w(n, b):
    open('/work/' + n, 'wb').write(b)


w('small.txt', b'hello sftp\n')
w('data.json', b'{"a": 1}\n')
w('empty', b'')
w('big.bin', r.randbytes(5 * 1024 * 1024 + 123))
w('mid.bin', r.randbytes(300 * 1024))
if os.environ.get('HUGE'):
    w('huge.bin', r.randbytes(100 * 1024 * 1024 + 7))
