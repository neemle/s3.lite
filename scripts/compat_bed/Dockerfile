# base image by digest (python:3.12-slim as pushed 2026-11-28), packages by exact version, the whole set (--no-deps, pip check)
FROM python:3.12-slim@sha256:5b5fe805d367f8f5a359ded6ab2652b7f9a206453ee6ee789c0045ba6ec15016
RUN pip install --no-cache-dir --no-deps --only-binary=:all: \
      boto3==1.44.13 botocore==1.44.13 s3transfer==0.19.3 jmespath==1.1.0 python-dateutil==2.9.0.post0 six==1.17.0 \
      urllib3==2.8.0 requests==2.34.2 certifi==2026.11.20 charset-normalizer==3.5.3 idna==3.20 \
      cryptography==50.0.2 cffi==2.1.1 pycparser==3.12 crc32c==2.9.post0 \
    && pip check
