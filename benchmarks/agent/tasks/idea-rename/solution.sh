git grep -lwz generateServiceName | xargs -0 sed -i 's/\bgenerateServiceName\b/generateCredentialServiceName/g'
