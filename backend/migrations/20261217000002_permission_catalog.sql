-- Permission catalog for the company-administration module.
-- Must stay identical to backend/src/authz/catalog.rs (enforced by the
-- integration test `catalog_matches_database`). Each later phase appends
-- its own module's keys in a new migration.
INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('company.profile.view',        'company', 'profile',     'view',      'View the company profile',                       false),
    ('company.profile.edit',        'company', 'profile',     'edit',      'Edit the company profile and branding',          false),
    ('company.settings.configure',  'company', 'settings',    'configure', 'Configure company-wide settings',                true),
    ('company.branches.view',       'company', 'branches',    'view',      'View branches and offices',                      false),
    ('company.branches.create',     'company', 'branches',    'create',    'Create branches',                                false),
    ('company.branches.edit',       'company', 'branches',    'edit',      'Edit branches',                                  false),
    ('company.branches.delete',     'company', 'branches',    'delete',    'Delete branches',                                false),
    ('company.departments.view',    'company', 'departments', 'view',      'View departments',                               false),
    ('company.departments.create',  'company', 'departments', 'create',    'Create departments',                             false),
    ('company.departments.edit',    'company', 'departments', 'edit',      'Edit departments',                               false),
    ('company.departments.delete',  'company', 'departments', 'delete',    'Delete departments',                             false),
    ('company.members.view',        'company', 'members',     'view',      'View company members',                           false),
    ('company.members.create',      'company', 'members',     'create',    'Invite people to the company',                   false),
    ('company.members.edit',        'company', 'members',     'edit',      'Edit memberships (title, branch, manager)',      false),
    ('company.members.delete',      'company', 'members',     'delete',    'Remove people from the company',                 true),
    ('company.members.assign',      'company', 'members',     'assign',    'Assign roles to members',                        true),
    ('company.roles.view',          'company', 'roles',       'view',      'View roles and their permissions',               false),
    ('company.roles.create',        'company', 'roles',       'create',    'Create roles',                                   true),
    ('company.roles.edit',          'company', 'roles',       'edit',      'Edit role permissions',                          true),
    ('company.roles.delete',        'company', 'roles',       'delete',    'Delete custom roles',                            true),
    ('audit.logs.view',             'audit',   'logs',        'view',      'View the audit log',                             true),
    ('audit.logs.export',           'audit',   'logs',        'export',    'Export the audit log',                           true);
